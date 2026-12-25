//! Account pictures against an in-process daemon with the simulated runtime: setting one from a
//! picture and a square, refusing what can't be used, clearing it, and its file going with the
//! account; and the picture travelling in account copies and settings backups.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::Client;
use cm_model::{BackupPassword, InstanceId};
use cm_proto::{
    AvatarCrop, CreateAccountArchive, DeleteInstance, ErrorCode, Event, InstanceAvatar,
    InstancePatch, InstanceTarget, InstanceView, OpenAccountArchive, SetInstanceAvatar,
    UpdateInstance, method,
};
use common::{TestDaemon, WAIT, backup, fast_timing, next_event, ready_instance};
use image::{ImageFormat, Rgba, RgbaImage};

/// Left half red, right half blue, so the chosen square shows in the result.
fn picture(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
    let picture = RgbaImage::from_fn(width, height, |x, _| {
        if x < width / 2 {
            Rgba([230, 20, 20, 255])
        } else {
            Rgba([20, 20, 230, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(picture)
        .into_rgb8()
        .write_to(&mut bytes, format)
        .unwrap();
    bytes.into_inner()
}

async fn set(
    client: &Client,
    instance: &str,
    bytes: &[u8],
    crop: Option<AvatarCrop>,
) -> Result<InstanceView, cm_proto::ApiError> {
    client
        .call::<method::InstanceSetAvatar>(SetInstanceAvatar {
            instance: instance.to_owned(),
            image: STANDARD.encode(bytes),
            crop,
        })
        .await
}

async fn fetch(client: &Client, id: InstanceId) -> Option<InstanceAvatar> {
    client
        .call::<method::InstanceAvatarGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
}

async fn version(client: &Client, id: InstanceId) -> Option<String> {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
        .instance
        .avatar
}

fn pixel(data_url: &str, x: u32, y: u32) -> [u8; 4] {
    let png = STANDARD
        .decode(data_url.strip_prefix("data:image/png;base64,").unwrap())
        .unwrap();
    let decoded = image::load_from_memory_with_format(&png, ImageFormat::Png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (512, 512));
    decoded.to_rgba8().get_pixel(x, y).0
}

#[tokio::test]
async fn a_picture_is_kept_as_a_square_png_and_every_window_hears_of_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    assert_eq!(version(&client, id).await, None);
    assert_eq!(fetch(&client, id).await, None);

    let mut events = client.subscribe(None).await.unwrap();
    let crop = AvatarCrop {
        x: 200.0,
        y: 0.0,
        size: 200.0,
    };
    let view = set(
        &client,
        "Work",
        &picture(400, 200, ImageFormat::Jpeg),
        Some(crop),
    )
    .await
    .unwrap();
    let marker = view.instance.avatar.clone().unwrap();
    assert_eq!(marker.len(), 16);
    let announced = next_event(
        &mut events,
        |event| matches!(event, Event::InstanceChanged(changed) if changed.instance.id == id),
    )
    .await;
    let Event::InstanceChanged(announced) = announced else {
        unreachable!()
    };
    assert_eq!(announced.instance.avatar.as_deref(), Some(marker.as_str()));

    let avatar = fetch(&client, id).await.unwrap();
    assert_eq!(avatar.version, marker);
    let blue = pixel(&avatar.data_url, 256, 256);
    assert!(blue[2] > 180 && blue[0] < 70, "the right half: {blue:?}");
    let file = daemon.paths.instance_dir(id).join("avatar.png");
    assert!(std::fs::read(&file).unwrap().starts_with(b"\x89PNG"));

    // Other settings keep it.
    let renamed = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                name: Some("Renamed".into()),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(renamed.instance.avatar.as_deref(), Some(marker.as_str()));

    // And so does a restart.
    drop(events);
    drop(client);
    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    assert_eq!(version(&client, id).await.as_deref(), Some(marker.as_str()));
    assert_eq!(fetch(&client, id).await.unwrap().version, marker);
    daemon.stop().await;
}

#[tokio::test]
async fn what_cannot_be_used_is_refused_and_changes_nothing() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let kept = set(&client, "Work", &picture(64, 64, ImageFormat::Png), None)
        .await
        .unwrap()
        .instance
        .avatar;

    let mut truncated = picture(64, 64, ImageFormat::Png);
    truncated.truncate(40);
    let mut bomb = picture(1, 1, ImageFormat::Png);
    bomb[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    bomb[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    for refused in [
        b"just some text".to_vec(),
        truncated,
        bomb,
        b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0".to_vec(),
    ] {
        let error = set(&client, "Work", &refused, None).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid);
    }
    let not_base64 = client
        .call::<method::InstanceSetAvatar>(SetInstanceAvatar {
            instance: "Work".into(),
            image: "%%%".into(),
            crop: None,
        })
        .await
        .unwrap_err();
    assert_eq!(not_base64.code, ErrorCode::AvatarInvalid);
    let too_large = client
        .call::<method::InstanceSetAvatar>(SetInstanceAvatar {
            instance: "Work".into(),
            image: "A".repeat(14 * 1024 * 1024),
            crop: None,
        })
        .await
        .unwrap_err();
    assert_eq!(too_large.code, ErrorCode::AvatarInvalid);
    let outside = set(
        &client,
        "Work",
        &picture(64, 64, ImageFormat::Png),
        Some(AvatarCrop {
            x: 40.0,
            y: 0.0,
            size: 40.0,
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(outside.code, ErrorCode::InvalidRequest);
    assert_eq!(outside.param("field"), Some("crop"));
    let nobody = set(&client, "Nobody", &picture(8, 8, ImageFormat::Png), None)
        .await
        .unwrap_err();
    assert_eq!(nobody.code, ErrorCode::NotFound);

    assert_eq!(version(&client, id).await, kept, "nothing changed");
    daemon.stop().await;
}

#[tokio::test]
async fn clearing_or_deleting_the_account_removes_the_file() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let folder = daemon.paths.instance_dir(id);
    set(&client, "claude1", &picture(30, 50, ImageFormat::Gif), None)
        .await
        .unwrap();
    assert!(folder.join("avatar.png").exists());

    let cleared = client
        .call::<method::InstanceClearAvatar>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap();
    assert_eq!(cleared.instance.avatar, None);
    assert!(!folder.join("avatar.png").exists());
    assert_eq!(fetch(&client, id).await, None);
    // Clearing again is fine.
    client
        .call::<method::InstanceClearAvatar>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();

    set(&client, "Work", &picture(30, 30, ImageFormat::WebP), None)
        .await
        .unwrap();
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    common::eventually(|| {
        let gone = !folder.exists();
        async move { gone }
    })
    .await;
    let trash = daemon.paths.data_dir().join("trash");
    common::eventually(|| {
        let trash = trash.clone();
        async move {
            std::fs::read_dir(&trash).map_or(true, |mut entries| entries.next().is_none())
        }
    })
    .await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_copy_and_a_backup_carry_the_picture() {
    let source = TestDaemon::start().await;
    let client = source.client().await;
    let id = ready_instance(&client, "Portable").await.instance.id;
    let marker = set(
        &client,
        "Portable",
        &picture(300, 200, ImageFormat::Png),
        None,
    )
    .await
    .unwrap()
    .instance
    .avatar
    .unwrap();
    let original = fetch(&client, id).await.unwrap();

    // Account copy (帳號搬移).
    let files = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(files.path())
        .unwrap()
        .join("portable.cmaccount");
    let password = BackupPassword::from("portable account password".to_owned());
    client
        .call::<method::AccountArchiveCreate>(CreateAccountArchive {
            instance_id: id,
            path: path.to_str().unwrap().into(),
            password: password.clone(),
            overwrite: false,
            without_browser: false,
            without_codex_worktrees: false,
            operation: None,
        })
        .await
        .unwrap();
    let destination = TestDaemon::start().await;
    let target = destination.client().await;
    let imported = tokio::time::timeout(
        WAIT * 6,
        target.call::<method::AccountArchiveImport>(OpenAccountArchive {
            path: path.to_str().unwrap().into(),
            password,
            operation: None,
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        version(&target, imported.id).await.as_deref(),
        Some(marker.as_str())
    );
    assert_eq!(
        fetch(&target, imported.id).await.unwrap().data_url,
        original.data_url
    );
    destination.stop().await;

    // Settings backup.
    let saved = files.path().join("settings.cmbackup");
    backup::create(&client, &saved).await.unwrap();
    let contents = backup::decrypt(&saved, backup::PASSWORD);
    assert!(contents["instances"][0]["avatarImage"].is_string());
    assert_eq!(contents["version"], 1);
    client
        .call::<method::InstanceClearAvatar>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap();
    backup::restore(&client, &saved).await.unwrap();
    assert_eq!(version(&client, id).await.as_deref(), Some(marker.as_str()));
    assert_eq!(
        fetch(&client, id).await.unwrap().data_url,
        original.data_url
    );
    source.stop().await;
}

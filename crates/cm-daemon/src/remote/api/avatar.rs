//! `account.avatar`'s answer: nothing when the account has no picture, the version alone when
//! the phone's copy is current, else the small picture.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_remote::api::{AccountAvatar, AccountAvatarQuery, ApiResponse, AvatarPicture};

use super::Shared;
use super::errors::to_phone;
use super::work::Job;
use crate::avatar::phone::Small;
use crate::remote::service::Answer;

/// The work of one `account.avatar`, of an account by its id alone.
pub(super) fn fetch(shared: &Shared, request: AccountAvatarQuery) -> Job {
    let machine = Arc::clone(&shared.machine);
    Job::Free(Box::pin(async move {
        let made = machine
            .avatar(request.account)
            .await
            .map_err(|error| to_phone(&error))?;
        Ok(Answer::ready(ApiResponse::AccountAvatar(for_phone(
            made,
            request.version.as_deref(),
        ))))
    }))
}

pub(super) fn for_phone(made: Option<Small>, kept: Option<&str>) -> AccountAvatar {
    let Some(made) = made else {
        return AccountAvatar::none();
    };
    if kept == Some(made.version.as_str()) {
        return AccountAvatar::unchanged(made.version);
    }
    AccountAvatar {
        picture: Some(AvatarPicture {
            media_type: made.media_type,
            size: made.size,
            data: STANDARD.encode(&made.bytes),
        }),
        version: Some(made.version),
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::ImageType;

    use super::*;

    #[test]
    fn sends_the_picture_only_when_the_phone_lacks_this_version() {
        let made = Small {
            version: "0123456789abcdef".to_owned(),
            media_type: ImageType::Png,
            size: 192,
            bytes: b"\x89PNG".to_vec(),
        };
        assert_eq!(
            for_phone(None, Some("0123456789abcdef")),
            AccountAvatar::none()
        );
        assert_eq!(
            for_phone(Some(made.clone()), Some("0123456789abcdef")),
            AccountAvatar::unchanged("0123456789abcdef")
        );
        let sent = for_phone(Some(made), Some("ffffffffffffffff"));
        let picture = sent.picture.unwrap();
        assert_eq!(sent.version.as_deref(), Some("0123456789abcdef"));
        assert_eq!((picture.media_type, picture.size), (ImageType::Png, 192));
        assert_eq!(STANDARD.decode(picture.data).unwrap(), b"\x89PNG");
    }
}

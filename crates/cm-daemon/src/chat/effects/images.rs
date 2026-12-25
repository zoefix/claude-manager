//! The images of messages on their way in: kept in the host's `images/` from the `send` that
//! names them for as long as the engine holds their message, so that it survives a restart
//! (stage2.md, daemon 重新啟動), and sent to Linux when the engine asks (`SaveImage`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_chat::wire::BridgeCommand;
use cm_proto::ApiError;
use cm_proto::chat::ChatImage;

use crate::chat::handle::DeliveredImage;
use crate::chat::runner::config::SavedImage;
use crate::chat_host::{Host, ImageKind, StoredImage, files};

#[derive(Default)]
pub(crate) struct SendImages {
    /// By the id the image store gave each.
    kept: HashMap<String, StoredImage>,
}

fn extension(kind: ImageKind) -> &'static str {
    match kind {
        ImageKind::Png => "png",
        ImageKind::Jpeg => "jpg",
        ImageKind::Gif => "gif",
        ImageKind::Webp => "webp",
    }
}

impl SendImages {
    /// Keeps a send's images in the host's folder; refused, keeping none, when one is not an
    /// image or they do not fit the host's limits. Their ids.
    pub(crate) async fn keep(
        &mut self,
        host: &Arc<Host>,
        images: Vec<DeliveredImage>,
    ) -> Result<Vec<String>, ApiError> {
        let mut ids = Vec::new();
        for delivered in images {
            let id = delivered.image.id.clone();
            if let Err(error) = self.keep_one(host, delivered).await {
                self.discard(host, &ids);
                return Err(error);
            }
            ids.push(id);
        }
        Ok(ids)
    }

    async fn keep_one(
        &mut self,
        host: &Arc<Host>,
        delivered: DeliveredImage,
    ) -> Result<(), ApiError> {
        let DeliveredImage { image, bytes } = delivered;
        let kind = ImageKind::sniff(&bytes)
            .ok_or_else(|| ApiError::invalid_request("send a PNG, JPEG, GIF or WebP image"))?;
        // A removal waits for this before it deletes the folder.
        let _saving = host.saving.lock().await;
        {
            let state = host.lock();
            if state.is_removed {
                return Err(ApiError::invalid_request("the chat has ended"));
            }
            files::fits(&state.images, 0, bytes.len() as u64)?;
        }
        let folder = host.folder.clone();
        let stored = tokio::task::spawn_blocking(move || files::write(&folder, &bytes, kind))
            .await
            .map_err(|error| crate::errors::internal("could not keep an image", &error))?
            .map_err(|error| crate::errors::internal("could not keep an image", &error))?;
        host.lock().images.push(stored.clone());
        self.kept.insert(image.id, stored);
        Ok(())
    }

    /// The images a restart kept for its queue, found among the host's.
    pub(crate) fn adopt(&mut self, host: &Host, saved: &[SavedImage]) {
        let state = host.lock();
        for image in saved {
            if let Some(stored) = state.images.iter().find(|stored| stored.id == image.stored) {
                self.kept.insert(image.image.id.clone(), stored.clone());
            }
        }
    }

    /// What `conversation.json` keeps of a message's images.
    pub(crate) fn saved(&self, images: &[ChatImage]) -> Vec<SavedImage> {
        images
            .iter()
            .filter_map(|image| {
                let stored = self.kept.get(&image.id)?;
                Some(SavedImage {
                    image: image.clone(),
                    stored: stored.id.clone(),
                })
            })
            .collect()
    }

    /// Lets go of those no message the engine holds has any more.
    pub(crate) fn keep_only(&mut self, host: &Arc<Host>, held: &HashSet<&str>) {
        let gone: Vec<String> = self
            .kept
            .keys()
            .filter(|id| !held.contains(id.as_str()))
            .cloned()
            .collect();
        self.discard(host, &gone);
    }

    pub(crate) fn discard(&mut self, host: &Arc<Host>, ids: &[String]) {
        for id in ids {
            let Some(stored) = self.kept.remove(id) else {
                continue;
            };
            host.lock().images.retain(|kept| kept.id != stored.id);
            let folder = host.folder.clone();
            tokio::task::spawn_blocking(move || files::remove(&folder, &stored));
        }
    }

    /// The image `id` as it was given; none once the host no longer has it.
    pub(crate) async fn read(&self, host: &Arc<Host>, id: &str) -> Option<(ImageKind, Vec<u8>)> {
        let stored = self.kept.get(id)?.clone();
        let (folder, kind) = (host.folder.clone(), stored.kind);
        let read = tokio::task::spawn_blocking(move || files::read(&folder, &stored)).await;
        Some((kind, read.ok()?.ok()?))
    }

    /// The bridge's `image` for `id`: what Linux saves for the CLI to attach. One the host no
    /// longer has goes empty, which the bridge answers with `image_failed`.
    pub(crate) async fn command(&mut self, host: &Arc<Host>, id: &str) -> BridgeCommand {
        let (ext, data) = match self.read(host, id).await {
            Some((kind, bytes)) => (extension(kind), STANDARD.encode(bytes)),
            None => {
                tracing::warn!(host = %host.id, "an image to send was not kept");
                ("png", String::new())
            }
        };
        BridgeCommand::Image {
            id: id.to_owned(),
            ext: ext.to_owned(),
            data,
        }
    }
}

use std::path::PathBuf;

use openmirror_core::protocol::continuity::{
    FileHashHeader, FileTransferHeader, FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH,
    FRAME_TYPE_FILE_TRANSFER_HEADER,
};
use openmirror_core::transport::file_transfer::{
    FileTransferReceiver, FileTransferSender, TransferRate, DEFAULT_TRANSFER_RATE_MBPS,
};
use openmirror_core::transport::quic::{IncomingFrame, QuicTransport};
use tokio::sync::mpsc;

use super::{ContinuityState, LanEvent, TransferUpdatePayload};

impl ContinuityState {
    fn incoming_dir(&self) -> PathBuf {
        if let Some(dir) = self
            .transfer_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return dir;
        }
        dirs::download_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("OpenMirror")
    }

    pub fn cancel_transfer(&self, id: &str) {
        self.cancelled_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string());
    }

    fn is_transfer_cancelled(&self, id: &str) -> bool {
        self.cancelled_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }
}

fn transfer_update(
    id: &str,
    name: &str,
    size: u64,
    transferred: u64,
    status: &str,
    error: Option<String>,
    path: Option<String>,
) -> TransferUpdatePayload {
    TransferUpdatePayload {
        id: id.to_string(),
        name: name.to_string(),
        size,
        transferred,
        status: status.to_string(),
        error,
        path,
    }
}

async fn emit_transfer(event_tx: &mpsc::Sender<LanEvent>, payload: TransferUpdatePayload) {
    let _ = event_tx.send(LanEvent::Transfer(payload)).await;
}

pub(super) struct OutgoingFile {
    pub(super) ui_id: String,
    pub(super) transfer_id: u64,
    pub(super) file_name: String,
    pub(super) data: Vec<u8>,
    pub(super) sha256: [u8; 32],
}

pub(super) async fn send_file_frames(
    transport: &QuicTransport,
    file: OutgoingFile,
    continuity: &ContinuityState,
    event_tx: &mpsc::Sender<LanEvent>,
) -> Result<(), String> {
    let OutgoingFile {
        ui_id,
        transfer_id,
        file_name,
        data,
        sha256,
    } = file;
    let ui_id = ui_id.as_str();
    let file_name = file_name.as_str();
    let sender = FileTransferSender::new(transfer_id, file_name, data, None, Some(sha256))
        .map_err(|e| e.to_string())?;
    let header = sender.header(0).map_err(|e| e.to_string())?;
    let size = sender.total_size();
    let rate = TransferRate::from_mbps(DEFAULT_TRANSFER_RATE_MBPS);
    transport
        .send_file_header(&header)
        .await
        .map_err(|e| e.to_string())?;
    emit_transfer(
        event_tx,
        transfer_update(ui_id, file_name, size, 0, "transferring", None, None),
    )
    .await;
    let mut offset = 0u64;
    while let Some(chunk) = sender.chunk_at(offset) {
        if continuity.is_transfer_cancelled(ui_id) {
            emit_transfer(
                event_tx,
                transfer_update(ui_id, file_name, size, offset, "cancelled", None, None),
            )
            .await;
            return Err("transfer cancelled".into());
        }
        transport
            .send_file_chunk(&chunk)
            .await
            .map_err(|e| e.to_string())?;
        offset += chunk.data.len() as u64;
        emit_transfer(
            event_tx,
            transfer_update(ui_id, file_name, size, offset, "transferring", None, None),
        )
        .await;
        let delay = rate.delay_for(chunk.data.len());
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
    }
    if continuity.is_transfer_cancelled(ui_id) {
        emit_transfer(
            event_tx,
            transfer_update(ui_id, file_name, size, offset, "cancelled", None, None),
        )
        .await;
        return Err("transfer cancelled".into());
    }
    let hash = sender
        .hash_at(offset)
        .ok_or_else(|| "file hash offset out of range".to_string())?;
    transport
        .send_file_hash(&hash)
        .await
        .map_err(|e| e.to_string())?;
    emit_transfer(
        event_tx,
        transfer_update(ui_id, file_name, size, offset, "completed", None, None),
    )
    .await;
    Ok(())
}

pub(super) async fn handle_incoming_file_frame(
    transport: &mut QuicTransport,
    frame: IncomingFrame,
    continuity: &ContinuityState,
    event_tx: &mpsc::Sender<LanEvent>,
) {
    match frame.frame_type {
        FRAME_TYPE_FILE_TRANSFER_HEADER => {
            let Ok(header) = FileTransferHeader::decode(&frame.payload) else {
                return;
            };
            let ui_id = format!("recv-{}", header.transfer_id);
            let already = continuity
                .incoming_files
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&header.transfer_id);
            if already {
                return;
            }
            let dir = continuity.incoming_dir();
            let receiver = match FileTransferReceiver::start(&header, &dir) {
                Ok(receiver) => receiver,
                Err(error) => {
                    emit_transfer(
                        event_tx,
                        transfer_update(
                            &ui_id,
                            &header.file_name,
                            header.total_size,
                            0,
                            "error",
                            Some(error.to_string()),
                            None,
                        ),
                    )
                    .await;
                    return;
                }
            };
            let resume = receiver.resume_message();
            let received = receiver.received();
            let name = header.file_name.clone();
            let total = header.total_size;
            continuity
                .incoming_files
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(header.transfer_id, receiver);
            emit_transfer(
                event_tx,
                transfer_update(&ui_id, &name, total, received, "transferring", None, None),
            )
            .await;
            let _ = transport.send_file_resume(&resume).await;
        }
        FRAME_TYPE_FILE_CHUNK => {
            let Ok(chunk) =
                openmirror_core::protocol::continuity::FileChunk::decode(&frame.payload)
            else {
                return;
            };
            let ui_id = format!("recv-{}", chunk.transfer_id);
            let update = {
                let mut files = continuity
                    .incoming_files
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let result = files
                    .get_mut(&chunk.transfer_id)
                    .map(|receiver| receiver.on_chunk(&chunk));
                match result {
                    Some(Ok(())) => files.get(&chunk.transfer_id).map(|receiver| {
                        transfer_update(
                            &ui_id,
                            receiver.file_name(),
                            receiver.total_size(),
                            receiver.received(),
                            "transferring",
                            None,
                            None,
                        )
                    }),
                    Some(Err(error)) => {
                        let message = error.to_string();
                        files.remove(&chunk.transfer_id).map(|receiver| {
                            let payload = transfer_update(
                                &ui_id,
                                receiver.file_name(),
                                receiver.total_size(),
                                receiver.received(),
                                "error",
                                Some(message),
                                None,
                            );
                            receiver.abort();
                            payload
                        })
                    }
                    None => None,
                }
            };
            if let Some(update) = update {
                emit_transfer(event_tx, update).await;
            }
        }
        FRAME_TYPE_FILE_HASH => {
            let Ok(hash) = FileHashHeader::decode(&frame.payload) else {
                return;
            };
            let ui_id = format!("recv-{}", hash.transfer_id);
            let outcome = {
                let mut files = continuity
                    .incoming_files
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let hash_matches = files
                    .get(&hash.transfer_id)
                    .map(|receiver| receiver.on_hash(&hash));
                match hash_matches {
                    Some(true) => {
                        let complete = files
                            .get(&hash.transfer_id)
                            .is_some_and(FileTransferReceiver::is_complete);
                        if complete {
                            files.remove(&hash.transfer_id).map(|receiver| {
                                let name = receiver.file_name().to_string();
                                let size = receiver.total_size();
                                match receiver.finish() {
                                    Ok(path) => transfer_update(
                                        &ui_id,
                                        &name,
                                        size,
                                        size,
                                        "completed",
                                        None,
                                        Some(path.to_string_lossy().into_owned()),
                                    ),
                                    Err(error) => transfer_update(
                                        &ui_id,
                                        &name,
                                        size,
                                        size,
                                        "error",
                                        Some(error.to_string()),
                                        None,
                                    ),
                                }
                            })
                        } else {
                            None
                        }
                    }
                    Some(false) => files.remove(&hash.transfer_id).map(|receiver| {
                        let payload = transfer_update(
                            &ui_id,
                            receiver.file_name(),
                            receiver.total_size(),
                            receiver.received(),
                            "error",
                            Some("file hash verification failed".into()),
                            None,
                        );
                        receiver.abort();
                        payload
                    }),
                    None => None,
                }
            };
            if let Some(update) = outcome {
                let completed = update.status == "completed";
                emit_transfer(event_tx, update).await;
                if completed {
                    let _ = transport.send_file_hash(&hash).await;
                }
            }
        }
        _ => {}
    }
}

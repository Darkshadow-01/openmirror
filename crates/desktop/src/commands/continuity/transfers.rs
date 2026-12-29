use std::path::PathBuf;
use std::time::Duration;

use openmirror_core::protocol::continuity::{
    FileHashHeader, FileResume, FileTransferHeader, FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH,
    FRAME_TYPE_FILE_TRANSFER_HEADER,
};
use openmirror_core::transport::file_transfer::{
    FileTransferReceiver, FileTransferSender, TransferRate, DEFAULT_TRANSFER_RATE_MBPS,
};
use openmirror_core::transport::quic::{IncomingFrame, QuicTransport};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{ContinuityState, LanEvent, TransferUpdatePayload};

/// Queued outgoing transfer: validated bytes waiting for the LAN leg.
pub(super) struct PendingFile {
    pub(super) ui_id: String,
    pub(super) transfer_id: u64,
    pub(super) file_name: String,
    pub(super) data: Vec<u8>,
    pub(super) sha256: [u8; 32],
    /// Bytes sent before the last pause/reconnect; the peer may still rewind.
    pub(super) offset: u64,
}

/// Cap on files held in RAM while offline or waiting behind another transfer.
pub(super) const MAX_PENDING_TRANSFERS: usize = 32;
/// How long a sender waits for the peer's `FileResume` after a header.
const RESUME_TIMEOUT: Duration = Duration::from_secs(10);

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
        self.paused_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        self.pending_files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|file| file.ui_id != id);
    }

    fn is_transfer_cancelled(&self, id: &str) -> bool {
        self.cancelled_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }

    pub fn pause_transfer(&self, id: &str) {
        self.paused_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string());
    }

    pub fn resume_transfer(&self, id: &str) {
        self.paused_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
    }

    pub(super) fn is_transfer_paused(&self, id: &str) -> bool {
        self.paused_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }

    pub(super) fn queue_transfer(&self, file: PendingFile) -> Result<(), String> {
        let mut pending = self.pending_files.lock().unwrap_or_else(|e| e.into_inner());
        if pending.len() >= MAX_PENDING_TRANSFERS {
            return Err("file transfer queue is full".into());
        }
        pending.push_back(file);
        Ok(())
    }

    /// Pop the oldest transfer that is not paused or cancelled.
    pub(super) fn take_next_pending(&self) -> Option<PendingFile> {
        let cancelled = self
            .cancelled_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let paused = self
            .paused_transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut pending = self.pending_files.lock().unwrap_or_else(|e| e.into_inner());
        let index = pending
            .iter()
            .position(|file| !paused.contains(&file.ui_id) && !cancelled.contains(&file.ui_id))?;
        pending.remove(index)
    }

    pub(super) fn requeue_transfer(&self, file: PendingFile) {
        let mut pending = self.pending_files.lock().unwrap_or_else(|e| e.into_inner());
        // The active file was already taken from the queue; requeueing it must
        // never drop it just because new files filled the queue meanwhile.
        pending.push_front(file);
    }
}

pub(super) fn transfer_update(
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

pub(super) async fn emit_transfer(
    event_tx: &mpsc::Sender<LanEvent>,
    payload: TransferUpdatePayload,
) {
    let _ = event_tx.send(LanEvent::Transfer(payload)).await;
}

pub(super) enum SendOutcome {
    Continue,
    Done,
    /// Paused or interrupted: put the bytes back at the current offset.
    Requeue,
    Failed,
}

/// One outgoing transfer driven by the LAN loop, one chunk per tick.
pub(super) struct ActiveSend {
    ui_id: String,
    sender: FileTransferSender,
    offset: u64,
    next_at: Instant,
    resume_deadline: Instant,
    resumed: bool,
}

impl ActiveSend {
    pub(super) async fn start(
        transport: &QuicTransport,
        file: PendingFile,
        event_tx: &mpsc::Sender<LanEvent>,
    ) -> Result<Self, String> {
        let PendingFile {
            ui_id,
            transfer_id,
            file_name,
            data,
            sha256,
            offset,
        } = file;
        let sender = FileTransferSender::new(transfer_id, file_name, data, None, Some(sha256))
            .map_err(|e| e.to_string())?;
        let header = sender.header(offset).map_err(|e| e.to_string())?;
        transport
            .send_file_header(&header)
            .await
            .map_err(|e| e.to_string())?;
        emit_transfer(
            event_tx,
            transfer_update(
                &ui_id,
                sender.file_name(),
                sender.total_size(),
                offset,
                "transferring",
                None,
                None,
            ),
        )
        .await;
        Ok(Self {
            ui_id,
            sender,
            offset,
            next_at: Instant::now(),
            resume_deadline: Instant::now() + RESUME_TIMEOUT,
            resumed: false,
        })
    }

    pub(super) fn ui_id(&self) -> &str {
        &self.ui_id
    }

    pub(super) fn file_name(&self) -> &str {
        self.sender.file_name()
    }

    pub(super) const fn total_size(&self) -> u64 {
        self.sender.total_size()
    }

    pub(super) const fn offset(&self) -> u64 {
        self.offset
    }

    /// Accept the peer's resume point. Ids and offsets outside the file are
    /// rejected (fail closed); the sender rewinds if the peer kept less.
    pub(super) fn on_resume(&mut self, resume: &FileResume) -> bool {
        if resume.transfer_id != self.sender.transfer_id()
            || resume.next_offset > self.sender.total_size()
        {
            return false;
        }
        self.offset = resume.next_offset;
        self.resumed = true;
        true
    }

    pub(super) async fn tick(
        &mut self,
        transport: &QuicTransport,
        continuity: &ContinuityState,
        event_tx: &mpsc::Sender<LanEvent>,
    ) -> SendOutcome {
        if continuity.is_transfer_cancelled(&self.ui_id) {
            emit_transfer(
                event_tx,
                transfer_update(
                    &self.ui_id,
                    self.sender.file_name(),
                    self.sender.total_size(),
                    self.offset,
                    "cancelled",
                    None,
                    None,
                ),
            )
            .await;
            return SendOutcome::Done;
        }
        if continuity.is_transfer_paused(&self.ui_id) {
            emit_transfer(
                event_tx,
                transfer_update(
                    &self.ui_id,
                    self.sender.file_name(),
                    self.sender.total_size(),
                    self.offset,
                    "paused",
                    None,
                    None,
                ),
            )
            .await;
            return SendOutcome::Requeue;
        }
        if !self.resumed {
            if Instant::now() >= self.resume_deadline {
                emit_transfer(
                    event_tx,
                    transfer_update(
                        &self.ui_id,
                        self.sender.file_name(),
                        self.sender.total_size(),
                        self.offset,
                        "error",
                        Some("peer did not acknowledge the file header".into()),
                        None,
                    ),
                )
                .await;
                return SendOutcome::Failed;
            }
            return SendOutcome::Continue;
        }
        if Instant::now() < self.next_at {
            return SendOutcome::Continue;
        }
        let total = self.sender.total_size();
        if self.offset < total {
            let Some(chunk) = self.sender.chunk_at(self.offset) else {
                return SendOutcome::Continue;
            };
            if let Err(error) = transport.send_file_chunk(&chunk).await {
                emit_transfer(
                    event_tx,
                    transfer_update(
                        &self.ui_id,
                        self.sender.file_name(),
                        total,
                        self.offset,
                        "error",
                        Some(error.to_string()),
                        None,
                    ),
                )
                .await;
                return SendOutcome::Failed;
            }
            self.offset += chunk.data.len() as u64;
            emit_transfer(
                event_tx,
                transfer_update(
                    &self.ui_id,
                    self.sender.file_name(),
                    total,
                    self.offset,
                    "transferring",
                    None,
                    None,
                ),
            )
            .await;
            self.next_at = Instant::now()
                + TransferRate::from_mbps(DEFAULT_TRANSFER_RATE_MBPS).delay_for(chunk.data.len());
            return SendOutcome::Continue;
        }
        let Some(hash) = self.sender.hash_at(total) else {
            return SendOutcome::Failed;
        };
        if let Err(error) = transport.send_file_hash(&hash).await {
            emit_transfer(
                event_tx,
                transfer_update(
                    &self.ui_id,
                    self.sender.file_name(),
                    total,
                    total,
                    "error",
                    Some(error.to_string()),
                    None,
                ),
            )
            .await;
            return SendOutcome::Failed;
        }
        emit_transfer(
            event_tx,
            transfer_update(
                &self.ui_id,
                self.sender.file_name(),
                total,
                total,
                "completed",
                None,
                None,
            ),
        )
        .await;
        SendOutcome::Done
    }

    pub(super) fn into_pending(self) -> PendingFile {
        let transfer_id = self.sender.transfer_id();
        let file_name = self.sender.file_name().to_string();
        let sha256 = self.sender.sha256();
        PendingFile {
            ui_id: self.ui_id,
            transfer_id,
            file_name,
            data: self.sender.into_data(),
            sha256,
            offset: self.offset,
        }
    }
}

pub(super) async fn handle_incoming_file_frame(
    transport: &mut QuicTransport,
    frame: IncomingFrame,
    continuity: &ContinuityState,
    event_tx: &mpsc::Sender<LanEvent>,
) {
    if !continuity.allows(openmirror_core::protocol::continuity::CAPABILITY_FILE_TRANSFER) {
        return;
    }
    match frame.frame_type {
        FRAME_TYPE_FILE_TRANSFER_HEADER => {
            let Ok(header) = FileTransferHeader::decode(&frame.payload) else {
                return;
            };
            let ui_id = format!("recv-{}", header.transfer_id);
            let existing = {
                let files = continuity
                    .incoming_files
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                files
                    .get(&header.transfer_id)
                    .map(|receiver| receiver.matches_header(&header))
            };
            if let Some(matches) = existing {
                if matches {
                    let (resume, received, name, total) = {
                        let files = continuity
                            .incoming_files
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        let receiver = files.get(&header.transfer_id);
                        (
                            receiver.map(FileTransferReceiver::resume_message),
                            receiver.map_or(0, FileTransferReceiver::received),
                            receiver.map(|r| r.file_name().to_string()),
                            receiver.map_or(0, FileTransferReceiver::total_size),
                        )
                    };
                    let Some(resume) = resume else { return };
                    let name = name.unwrap_or_default();
                    emit_transfer(
                        event_tx,
                        transfer_update(&ui_id, &name, total, received, "transferring", None, None),
                    )
                    .await;
                    let _ = transport.send_file_resume(&resume).await;
                    return;
                }
                let collision = continuity
                    .incoming_files
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&header.transfer_id);
                if let Some(receiver) = collision {
                    let payload = transfer_update(
                        &ui_id,
                        receiver.file_name(),
                        receiver.total_size(),
                        receiver.received(),
                        "error",
                        Some("file transfer id reused for a different file".into()),
                        None,
                    );
                    receiver.abort();
                    emit_transfer(event_tx, payload).await;
                }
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

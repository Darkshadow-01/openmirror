use openmirror_core::transport::adb;
use tonic::{Request, Response, Status};

pub mod openmirror_grpc {
    tonic::include_proto!("openmirror");
}

use openmirror_grpc::open_mirror_server::{OpenMirror, OpenMirrorServer};
use openmirror_grpc::{
    ConnectRequest, ConnectResponse, Device, DevicePlatform, DisconnectRequest, DisconnectResponse,
    Frame, GetStatusRequest, GetStatusResponse, ListDevicesRequest, ListDevicesResponse,
    ScreenshotRequest, ScreenshotResponse, SendKeyRequest, SendKeyResponse, SendScrollRequest,
    SendScrollResponse, SendTouchRequest, SendTouchResponse, SessionStatus, StreamFramesRequest,
    TransportType,
};

pub struct GrpcService;

#[tonic::async_trait]
impl OpenMirror for GrpcService {
    async fn list_devices(
        &self,
        _request: Request<ListDevicesRequest>,
    ) -> Result<Response<ListDevicesResponse>, Status> {
        let devices = adb::list_devices()
            .await
            .map_err(|e| Status::internal(e.to_string()))?;

        let devices = devices
            .into_iter()
            .map(|d| Device {
                serial: d.serial,
                model: String::new(),
                state: d.state,
                platform: DevicePlatform::PlatformAndroid.into(),
                transport: TransportType::TransportUnknown.into(),
            })
            .collect();

        Ok(Response::new(ListDevicesResponse { devices }))
    }

    async fn connect_device(
        &self,
        request: Request<ConnectRequest>,
    ) -> Result<Response<ConnectResponse>, Status> {
        let req = request.into_inner();
        // ponytail: stub — real connect logic lives in session manager
        Ok(Response::new(ConnectResponse {
            success: false,
            session_id: String::new(),
            error: format!("connect to {} not yet wired", req.serial),
        }))
    }

    async fn disconnect(
        &self,
        request: Request<DisconnectRequest>,
    ) -> Result<Response<DisconnectResponse>, Status> {
        let _req = request.into_inner();
        Ok(Response::new(DisconnectResponse { success: true }))
    }

    async fn get_status(
        &self,
        _request: Request<GetStatusRequest>,
    ) -> Result<Response<GetStatusResponse>, Status> {
        Ok(Response::new(GetStatusResponse {
            status: Some(SessionStatus {
                connected: false,
                bytes_sent: 0,
                bytes_received: 0,
                frames_rendered: 0,
                latency_ms: 0.0,
            }),
        }))
    }

    type StreamFramesStream = tokio_stream::wrappers::ReceiverStream<Result<Frame, Status>>;

    async fn stream_frames(
        &self,
        _request: Request<StreamFramesRequest>,
    ) -> Result<Response<Self::StreamFramesStream>, Status> {
        let (_tx, rx) = tokio::sync::mpsc::channel(16);
        Ok(Response::new(tokio_stream::wrappers::ReceiverStream::new(
            rx,
        )))
    }

    async fn send_touch(
        &self,
        request: Request<SendTouchRequest>,
    ) -> Result<Response<SendTouchResponse>, Status> {
        let _req = request.into_inner();
        Ok(Response::new(SendTouchResponse { success: true }))
    }

    async fn send_key(
        &self,
        request: Request<SendKeyRequest>,
    ) -> Result<Response<SendKeyResponse>, Status> {
        let _req = request.into_inner();
        Ok(Response::new(SendKeyResponse { success: true }))
    }

    async fn send_scroll(
        &self,
        request: Request<SendScrollRequest>,
    ) -> Result<Response<SendScrollResponse>, Status> {
        let _req = request.into_inner();
        Ok(Response::new(SendScrollResponse { success: true }))
    }

    async fn screenshot(
        &self,
        request: Request<ScreenshotRequest>,
    ) -> Result<Response<ScreenshotResponse>, Status> {
        let _req = request.into_inner();
        Ok(Response::new(ScreenshotResponse {
            jpeg: Vec::new(),
            width: 0,
            height: 0,
        }))
    }
}

pub async fn run_server(port: u16) -> Result<(), Box<dyn std::error::Error>> {
    let addr = format!("127.0.0.1:{port}").parse()?;
    let service = GrpcService;
    tonic::transport::Server::builder()
        .add_service(OpenMirrorServer::new(service))
        .serve(addr)
        .await?;
    Ok(())
}

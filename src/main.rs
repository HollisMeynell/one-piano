mod app;
mod midi;
mod playback;
mod state;
mod sync;
mod web;

use app::App;
use std::error::Error;
use tokio::{net::TcpListener, signal, sync::mpsc};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("piano_self=info,tower_http=warn")),
        )
        .init();

    let (events, receiver) = mpsc::unbounded_channel();
    let midi_commands = midi::start(events);
    let app = App::start(midi_commands);
    let midi_events = tokio::spawn(app::forward_midi(app.clone(), receiver));

    let server_result = match TcpListener::bind(("127.0.0.1", 14328)).await {
        Ok(listener) => {
            info!("服务已启动: http://127.0.0.1:14328");
            axum::serve(listener, web::router(app.clone()))
                .with_graceful_shutdown(shutdown_signal(app.clone()))
                .await
        }
        Err(error) => {
            error!(%error, "无法监听 127.0.0.1:14328");
            Err(error)
        }
    };

    app.begin_shutdown();
    let shutdown_result = app.shutdown().await;
    let events_result = midi_events.await;
    server_result?;
    events_result?;
    shutdown_result.map_err(std::io::Error::other)?;
    Ok(())
}

async fn shutdown_signal(app: App) {
    #[cfg(unix)]
    {
        let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("无法注册 SIGTERM 处理器");
        tokio::select! {
            result = signal::ctrl_c() => {
                if let Err(error) = result {
                    error!(%error, "无法监听 Ctrl+C");
                }
            }
            _ = terminate.recv() => {}
        }
    }

    #[cfg(not(unix))]
    if let Err(error) = signal::ctrl_c().await {
        error!(%error, "无法监听 Ctrl+C");
    }

    info!("正在停止服务");
    app.begin_shutdown();
}

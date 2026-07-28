use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use anan_infer::LargeZhInferer;
use anan_render::{ImageForm, ImageLoadMode, ImageSize, Renderer, font_size, is_image_category};
use axum::{
    Router,
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use clap::Parser;
use serde::Deserialize;

type AppError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Deserialize)]
struct ImageQuery {
    word: Option<String>,
    emotion: Option<String>,
    form: Option<String>,
    isize: Option<String>,
    fsize: Option<u8>,
}

#[derive(Parser)]
struct ServerOptions {
    #[arg(long, default_value = "0.0.0.0")]
    host: IpAddr,

    #[arg(long, default_value_t = 8000)]
    port: u16,

    #[arg(long, default_value = "realtime")]
    image_load_mode: String,
}

#[derive(Clone)]
struct ServerState {
    renderer: Renderer,
    emotion_inferer: Arc<LargeZhInferer>,
}

impl ServerState {
    fn load(
        assets_directory: &std::path::Path,
        image_load_mode: ImageLoadMode,
    ) -> Result<Self, AppError> {
        Ok(Self {
            renderer: Renderer::load(assets_directory, image_load_mode)?,
            emotion_inferer: Arc::new(LargeZhInferer::load()?),
        })
    }
}

#[tokio::main]
async fn main() {
    let options = ServerOptions::parse();
    let image_load_mode = ImageLoadMode::parse(&options.image_load_mode)
        .expect("image-load-mode must be realtime or preload");
    let assets_directory = std::env::current_exe()
        .expect("failed to determine the executable directory")
        .parent()
        .expect("the executable has no parent directory")
        .to_path_buf()
        .join("assets");
    let state = ServerState::load(&assets_directory, image_load_mode)
        .expect("failed to load application state");
    let app = Router::new()
        .route("/", get(create_image_response))
        .with_state(state);
    let address = SocketAddr::new(options.host, options.port);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("failed to bind HTTP listener");

    println!("Listening on http://{address}");
    axum::serve(listener, app)
        .await
        .expect("HTTP server stopped unexpectedly");
}

async fn create_image_response(
    State(state): State<ServerState>,
    Query(query): Query<ImageQuery>,
) -> Response {
    let Some(word) = query.word else {
        return error_response(StatusCode::BAD_REQUEST, "word is required");
    };
    if word.is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "word is required");
    }
    let form = match ImageForm::parse(query.form.as_deref()) {
        Ok(form) => form,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };

    let size = match ImageSize::parse(query.isize.as_deref()) {
        Ok(size) => size,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };
    let font_size = match font_size(query.fsize) {
        Ok(font_size) => font_size,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };
    let category = match query.emotion.as_deref() {
        Some(category) if is_image_category(form, category) => category,
        Some(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "emotion is not available for the selected form",
            );
        }
        None => match state.emotion_inferer.infer(&word, form) {
            Ok(category) => category,
            Err(error) => {
                eprintln!("failed to infer emotion: {error}");
                return error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "failed to infer emotion",
                );
            }
        },
    };

    match state
        .renderer
        .render_png(&word, category, form, size, font_size)
    {
        Ok(content) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))],
            content,
        )
            .into_response(),
        Err(error) => {
            eprintln!("failed to render image: {error}");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "failed to render image")
        }
    }
}

fn error_response(status: StatusCode, message: &'static str) -> Response {
    (status, message).into_response()
}

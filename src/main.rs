mod assets;
mod emotion;
mod renderer;

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use assets::{
    AppState, FONT_FILE, ImageForm, ImageLoadMode, executable_directory, is_image_category,
};
use axum::{
    Router,
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use clap::Parser;
use emotion::EmotionClassifier;
use renderer::{ImageSize, font_size, render_image};
use serde::Deserialize;

type AppError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Deserialize)]
struct ImageQuery {
    word: Option<String>,
    emotion: Option<String>,
    form: Option<ImageForm>,
    isize: Option<String>,
    fsize: Option<u8>,
}

#[derive(Parser)]
struct ServerOptions {
    #[arg(long, default_value = "0.0.0.0")]
    host: IpAddr,

    #[arg(long, default_value_t = 8000)]
    port: u16,

    #[arg(long, value_enum, default_value_t = ImageLoadMode::Realtime)]
    image_load_mode: ImageLoadMode,
}

#[derive(Clone)]
struct ServerState {
    assets: AppState,
    emotion_classifier: Arc<EmotionClassifier>,
}

impl ServerState {
    fn load(
        assets_directory: &std::path::Path,
        font_path: &std::path::Path,
        image_load_mode: ImageLoadMode,
    ) -> Result<Self, AppError> {
        Ok(Self {
            assets: AppState::load(assets_directory, font_path, image_load_mode)?,
            emotion_classifier: Arc::new(EmotionClassifier::load()?),
        })
    }
}

#[tokio::main]
async fn main() {
    let options = ServerOptions::parse();
    let assets_directory = executable_directory()
        .expect("failed to determine the executable directory")
        .join("assets");
    println!("Loading emotion model...");
    let state = ServerState::load(
        &assets_directory,
        &assets_directory.join(FONT_FILE),
        options.image_load_mode,
    )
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
    let form = query.form.unwrap_or_default();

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
        None => match state.emotion_classifier.infer(&word) {
            Ok(category) if is_image_category(form, category) => category,
            Ok(_) => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "inferred emotion is not available for the selected form; specify emotion",
                );
            }
            Err(error) => {
                eprintln!("failed to infer emotion: {error}");
                return error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "failed to infer emotion",
                );
            }
        },
    };

    match render_image(&word, category, form, size, font_size, &state.assets) {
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

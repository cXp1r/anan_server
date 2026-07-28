use std::borrow::Cow;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anan_infer::LargeZhInferer;
use anan_render::{ImageForm, ImageLoadMode, ImageSize, Renderer};
use arboard::{Clipboard, ImageData};
use eframe::{NativeOptions, egui};
use egui::{FontData, FontDefinitions, FontFamily, FontId, TextStyle};
use enigo::{Direction, Enigo, Key as EnigoKey, Keyboard};
use rdev::{Event, EventType, Key, listen};
use serde::Deserialize;

const CONFIG_FILE: &str = "config.toml";
const DEFAULT_HOTKEY: &str = "Ctrl+Shift+C";
const INPUT_SETTLE_DELAY: Duration = Duration::from_millis(20);
const PASTE_BEFORE_ENTER_DELAY: Duration = Duration::from_millis(100);
const HOTKEY_RELEASE_TIMEOUT: Duration = Duration::from_millis(800);
const CLIPBOARD_COPY_TIMEOUT: Duration = Duration::from_secs(1);
const INPUT_RETRY_ATTEMPTS: usize = 3;
const INPUT_RETRY_DELAY: Duration = Duration::from_millis(80);

#[derive(Debug, Deserialize)]
struct RawConfig {
    hotkey: Option<String>,
    infer_enabled: Option<bool>,
    default_emotion: Option<String>,
    form: Option<String>,
    image_size: Option<String>,
    font_size: Option<u8>,
}

#[derive(Clone, Debug)]
struct Config {
    hotkey: Hotkey,
    infer_enabled: bool,
    default_emotion: String,
    form: ImageForm,
    image_size: ImageSize,
    font_size: u8,
}

#[derive(Clone, Debug)]
struct Hotkey {
    ctrl: bool,
    shift: bool,
    alt: bool,
    meta: bool,
    key: Option<Key>,
}

#[derive(Clone, Debug)]
enum ProcessMode {
    InferThenRender,
    RenderOnly,
}

#[derive(Debug)]
struct AppResult {
    text: String,
    category: String,
    image: Option<egui::ColorImage>,
}

struct AnanApp {
    config: Config,
    status: String,
    last_text: String,
    last_category: String,
    last_image: Option<egui::TextureHandle>,
    use_infer: bool,
    mode: ProcessMode,
    receiver: Receiver<HotkeyEvent>,
    recording_keys: Arc<Mutex<bool>>,
}

#[derive(Debug)]
enum HotkeyEvent {
    Triggered,
    Result(AppResult),
    Error(String),
    RecordedHotkey(String),
}

impl Config {
    fn load(base_dir: PathBuf) -> Self {
        let config_path = base_dir.join(CONFIG_FILE);
        let raw = fs::read_to_string(&config_path)
            .ok()
            .and_then(|content| toml::from_str::<RawConfig>(&content).ok())
            .unwrap_or_default();

        let hotkey = raw
            .hotkey
            .as_deref()
            .unwrap_or(DEFAULT_HOTKEY)
            .parse()
            .unwrap_or_else(|error| {
                eprintln!("failed to parse hotkey: {error}, using default");
                DEFAULT_HOTKEY.parse().unwrap()
            });

        let form = raw
            .form
            .as_deref()
            .and_then(|value| ImageForm::parse(Some(value)).ok())
            .unwrap_or_default();

        let image_size = raw
            .image_size
            .as_deref()
            .and_then(|value| ImageSize::parse(Some(value)).ok())
            .unwrap_or(ImageSize::Smaller);

        Self {
            hotkey,
            infer_enabled: raw.infer_enabled.unwrap_or(true),
            default_emotion: raw.default_emotion.unwrap_or_else(|| "happy".to_string()),
            form,
            image_size,
            font_size: raw.font_size.unwrap_or(80),
        }
    }
}

impl Default for RawConfig {
    fn default() -> Self {
        Self {
            hotkey: Some(DEFAULT_HOTKEY.to_string()),
            infer_enabled: Some(true),
            default_emotion: Some("happy".to_string()),
            form: Some("normal".to_string()),
            image_size: Some("smaller".to_string()),
            font_size: Some(80),
        }
    }
}

impl std::str::FromStr for Hotkey {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let mut hotkey = Hotkey {
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
            key: None,
        };

        for token in value.split('+').map(|token| token.trim().to_lowercase()) {
            match token.as_str() {
                "ctrl" | "control" => hotkey.ctrl = true,
                "shift" => hotkey.shift = true,
                "alt" | "option" => hotkey.alt = true,
                "meta" | "cmd" | "command" => hotkey.meta = true,
                "enter" | "return" => hotkey.key = Some(Key::Return),
                "a" => hotkey.key = Some(Key::KeyA),
                "b" => hotkey.key = Some(Key::KeyB),
                "c" => hotkey.key = Some(Key::KeyC),
                "d" => hotkey.key = Some(Key::KeyD),
                "e" => hotkey.key = Some(Key::KeyE),
                "f" => hotkey.key = Some(Key::KeyF),
                "g" => hotkey.key = Some(Key::KeyG),
                "h" => hotkey.key = Some(Key::KeyH),
                "i" => hotkey.key = Some(Key::KeyI),
                "j" => hotkey.key = Some(Key::KeyJ),
                "k" => hotkey.key = Some(Key::KeyK),
                "l" => hotkey.key = Some(Key::KeyL),
                "m" => hotkey.key = Some(Key::KeyM),
                "n" => hotkey.key = Some(Key::KeyN),
                "o" => hotkey.key = Some(Key::KeyO),
                "p" => hotkey.key = Some(Key::KeyP),
                "q" => hotkey.key = Some(Key::KeyQ),
                "r" => hotkey.key = Some(Key::KeyR),
                "s" => hotkey.key = Some(Key::KeyS),
                "t" => hotkey.key = Some(Key::KeyT),
                "u" => hotkey.key = Some(Key::KeyU),
                "v" => hotkey.key = Some(Key::KeyV),
                "w" => hotkey.key = Some(Key::KeyW),
                "x" => hotkey.key = Some(Key::KeyX),
                "y" => hotkey.key = Some(Key::KeyY),
                "z" => hotkey.key = Some(Key::KeyZ),
                _ => {
                    return Err(format!("unsupported hotkey token: {token}"));
                }
            }
        }

        if hotkey.key.is_none() {
            return Err("hotkey must contain a trigger key".to_string());
        }

        Ok(hotkey)
    }
}

impl Hotkey {
    fn matches(&self, pressed: &HashSet<Key>) -> bool {
        let ctrl_pressed =
            pressed.contains(&Key::ControlLeft) || pressed.contains(&Key::ControlRight);
        let shift_pressed = pressed.contains(&Key::ShiftLeft) || pressed.contains(&Key::ShiftRight);
        let alt_pressed = pressed.contains(&Key::Alt) || pressed.contains(&Key::AltGr);
        let meta_pressed = pressed.contains(&Key::MetaLeft) || pressed.contains(&Key::MetaRight);

        let key_pressed = self.key.map_or(false, |key| pressed.contains(&key));
        (!self.ctrl || ctrl_pressed)
            && (!self.shift || shift_pressed)
            && (!self.alt || alt_pressed)
            && (!self.meta || meta_pressed)
            && key_pressed
    }

    fn any_part_pressed(&self, pressed: &HashSet<Key>) -> bool {
        let ctrl_pressed =
            pressed.contains(&Key::ControlLeft) || pressed.contains(&Key::ControlRight);
        let shift_pressed = pressed.contains(&Key::ShiftLeft) || pressed.contains(&Key::ShiftRight);
        let alt_pressed = pressed.contains(&Key::Alt) || pressed.contains(&Key::AltGr);
        let meta_pressed = pressed.contains(&Key::MetaLeft) || pressed.contains(&Key::MetaRight);
        let key_pressed = self.key.map_or(false, |key| pressed.contains(&key));

        (self.ctrl && ctrl_pressed)
            || (self.shift && shift_pressed)
            || (self.alt && alt_pressed)
            || (self.meta && meta_pressed)
            || key_pressed
    }

    fn display(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.meta {
            parts.push("Meta");
        }
        let key_name = match self.key {
            Some(Key::KeyA) => "A",
            Some(Key::KeyB) => "B",
            Some(Key::KeyC) => "C",
            Some(Key::KeyD) => "D",
            Some(Key::KeyE) => "E",
            Some(Key::KeyF) => "F",
            Some(Key::KeyG) => "G",
            Some(Key::KeyH) => "H",
            Some(Key::KeyI) => "I",
            Some(Key::KeyJ) => "J",
            Some(Key::KeyK) => "K",
            Some(Key::KeyL) => "L",
            Some(Key::KeyM) => "M",
            Some(Key::KeyN) => "N",
            Some(Key::KeyO) => "O",
            Some(Key::KeyP) => "P",
            Some(Key::KeyQ) => "Q",
            Some(Key::KeyR) => "R",
            Some(Key::KeyS) => "S",
            Some(Key::KeyT) => "T",
            Some(Key::KeyU) => "U",
            Some(Key::KeyV) => "V",
            Some(Key::KeyW) => "W",
            Some(Key::KeyX) => "X",
            Some(Key::KeyY) => "Y",
            Some(Key::KeyZ) => "Z",
            Some(Key::Return) => "Enter",
            _ => "Unknown",
        };
        parts.push(key_name);
        parts.join("+")
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.parse().unwrap(),
            infer_enabled: true,
            default_emotion: "happy".to_string(),
            form: ImageForm::default(),
            image_size: ImageSize::Smaller,
            font_size: 80,
        }
    }
}

impl AnanApp {
    fn new(
        config: Config,
        receiver: Receiver<HotkeyEvent>,
        recording_keys: Arc<Mutex<bool>>,
    ) -> Self {
        Self {
            config,
            status: "等待热键触发...".to_string(),
            last_text: String::new(),
            last_category: String::new(),
            last_image: None,
            use_infer: true,
            mode: ProcessMode::InferThenRender,
            receiver,
            recording_keys,
        }
    }
}

impl eframe::App for AnanApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                HotkeyEvent::Triggered => {
                    self.status = "热键已触发，正在获取剪贴板并处理...".to_string();
                }
                HotkeyEvent::Result(result) => {
                    self.last_text = result.text.clone();
                    self.last_category = result.category.clone();
                    self.status = "已完成渲染并粘贴".to_string();
                    if let Some(image) = result.image {
                        self.last_image = Some(ctx.load_texture(
                            "result_image",
                            image,
                            egui::TextureOptions::default(),
                        ));
                    }
                }
                HotkeyEvent::Error(error) => {
                    self.status = format!("执行错误: {error}");
                }
                HotkeyEvent::RecordedHotkey(hotkey) => {
                    self.status = format!("录制到按键: {hotkey}");
                }
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("anan_gui 控制面板");
            ui.label(format!("全局热键: {}", self.config.hotkey.display()));
            if ui.button("录制按键").clicked() {
                if let Ok(mut recording) = self.recording_keys.lock() {
                    *recording = true;
                }
                self.status = "正在录制按键...".to_string();
                log_event("recorder: armed");
            }
            ui.horizontal(|ui| {
                ui.label("处理模式:");
                if ui.checkbox(&mut self.use_infer, "启用 infer").clicked() {
                    self.mode = if self.use_infer {
                        ProcessMode::InferThenRender
                    } else {
                        ProcessMode::RenderOnly
                    };
                }
            });
            ui.label(format!("当前状态: {}", self.status));
            ui.separator();
            ui.label(format!("默认 emotion: {}", self.config.default_emotion));
            ui.label(format!("Render Form: {:?}", self.config.form));
            ui.label(format!("Render Size: {:?}", self.config.image_size));
            ui.label(format!("Font size: {}", self.config.font_size));
            ui.separator();
            ui.label("最新剪贴板文本:");
            ui.add(egui::TextEdit::multiline(&mut self.last_text).desired_rows(4));
            ui.label(format!("最近推断/渲染分类: {}", self.last_category));
            if let Some(texture) = &self.last_image {
                ui.image(texture);
            }
            if ui.button("立即执行一次热键逻辑").clicked() {
                let config = self.config.clone();
                let use_infer = self.use_infer;
                let config = Config {
                    infer_enabled: use_infer,
                    ..config
                };
                let inferer = LargeZhInferer::load().expect("failed to load infer model");
                let renderer = Renderer::load(
                    &directory_of_exe().unwrap().join("assets"),
                    ImageLoadMode::Realtime,
                )
                .expect("failed to load renderer");
                let result = perform_clipboard_action(&config, &inferer, &renderer);
                match result {
                    Ok(result) => {
                        self.last_text = result.text;
                        self.last_category = result.category;
                        self.status = "手动处理完成".to_string();
                    }
                    Err(error) => {
                        self.status = format!("手动处理失败: {error}");
                    }
                }
            }
        });
    }
}

fn directory_of_exe() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|parent| parent.to_path_buf()))
}

fn main() {
    let base_dir = directory_of_exe()
        .unwrap_or_else(|| std::env::current_dir().expect("failed to find current directory"));
    let config = Config::load(base_dir.clone());
    let assets_dir = base_dir.join("assets");

    let renderer = match Renderer::load(&assets_dir, ImageLoadMode::Realtime) {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("renderer 初始化失败: {error}");
            return;
        }
    };

    let inferer = match LargeZhInferer::load() {
        Ok(inferer) => inferer,
        Err(error) => {
            eprintln!("infer 模型加载失败: {error}");
            return;
        }
    };

    let (sender, receiver) = mpsc::channel();
    let (process_sender, process_receiver) = mpsc::channel();
    let config_for_listener = config.clone();
    let config_for_worker = config.clone();
    let sender_for_listener = sender.clone();
    let sender_for_worker = sender.clone();
    let process_sender_for_listener = process_sender.clone();
    let recording_keys = Arc::new(Mutex::new(false));
    let recording_keys_for_listener = recording_keys.clone();
    let recording_keys_for_app = recording_keys.clone();

    thread::spawn(move || {
        run_clipboard_worker(
            config_for_worker,
            inferer,
            renderer,
            process_receiver,
            sender_for_worker,
        );
    });

    thread::spawn(move || {
        if let Err(error) = listen_hotkey_loop(
            config_for_listener,
            sender_for_listener,
            process_sender_for_listener,
            recording_keys_for_listener,
        ) {
            eprintln!("全局钩子启动失败: {error}");
        }
    });

    let native_options = NativeOptions::default();
    let _ = eframe::run_native(
        "anan_gui",
        native_options,
        Box::new(move |cc| {
            let app = AnanApp::new(config, receiver, recording_keys_for_app);
            if let Some(font_data) = load_font_data(&base_dir) {
                let mut fonts = FontDefinitions::default();
                fonts
                    .font_data
                    .insert("source_han_serif".to_owned(), font_data);
                fonts.families.insert(
                    FontFamily::Proportional,
                    vec!["source_han_serif".to_owned()],
                );
                fonts
                    .families
                    .insert(FontFamily::Monospace, vec!["source_han_serif".to_owned()]);
                cc.egui_ctx.set_fonts(fonts);
                let mut style = (*cc.egui_ctx.style()).clone();
                style
                    .text_styles
                    .insert(TextStyle::Body, FontId::new(16.0, FontFamily::Proportional));
                cc.egui_ctx.set_style(style);
            }
            Ok(Box::new(app))
        }),
    );
}

fn load_font_data(base_dir: &PathBuf) -> Option<FontData> {
    let font_path = base_dir.join("assets").join("SourceHanSerifSC.otf");
    let font_bytes = std::fs::read(font_path).ok()?;
    Some(FontData::from_owned(font_bytes))
}

fn log_event(message: impl AsRef<str>) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();
    let line = format!("[{timestamp}] {}\n", message.as_ref());
    let log_path = directory_of_exe()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join("anan_gui.log");

    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        use std::io::Write;
        let _ = file.write_all(line.as_bytes());
    }
}

fn run_clipboard_worker(
    config: Config,
    inferer: LargeZhInferer,
    renderer: Renderer,
    receiver: Receiver<()>,
    sender: Sender<HotkeyEvent>,
) {
    while receiver.recv().is_ok() {
        log_event("worker: action started");
        match perform_clipboard_action(&config, &inferer, &renderer) {
            Ok(result) => {
                log_event("worker: action finished");
                sender.send(HotkeyEvent::Result(result)).ok();
            }
            Err(error) => {
                log_event(format!("worker: action failed: {error}"));
                sender.send(HotkeyEvent::Error(error)).ok();
            }
        }
    }
}

fn listen_hotkey_loop(
    config: Config,
    sender: Sender<HotkeyEvent>,
    process_sender: Sender<()>,
    recording_keys: Arc<Mutex<bool>>,
) -> Result<(), String> {
    let pressed_keys = Arc::new(Mutex::new(HashSet::new()));
    let triggered = Arc::new(Mutex::new(false));
    let hotkey = config.hotkey.clone();
    let sender2 = sender.clone();

    listen(move |event: Event| {
        let mut pressed = pressed_keys.lock().unwrap();
        match event.event_type {
            EventType::KeyPress(key) => {
                pressed.insert(key);
                if let Some(recorded_hotkey) =
                    record_hotkey_if_armed(&recording_keys, &pressed, key)
                {
                    log_event(format!("recorder: recorded {recorded_hotkey}"));
                    sender2
                        .send(HotkeyEvent::RecordedHotkey(recorded_hotkey))
                        .ok();
                    return;
                }
                if hotkey.matches(&pressed) {
                    let mut already = triggered.lock().unwrap();
                    if !*already {
                        *already = true;
                        log_event("hotkey: pressed");
                        sender2.send(HotkeyEvent::Triggered).ok();
                        let process_sender = process_sender.clone();
                        let pressed_keys_for_process = pressed_keys.clone();
                        let hotkey_for_process = hotkey.clone();
                        thread::spawn(move || {
                            let elapsed = wait_for_hotkey_release(
                                &pressed_keys_for_process,
                                &hotkey_for_process,
                            );
                            log_event(format!("hotkey: released after {} ms", elapsed.as_millis()));
                            process_sender.send(()).ok();
                        });
                    }
                }
            }
            EventType::KeyRelease(key) => {
                pressed.remove(&key);
                let mut already = triggered.lock().unwrap();
                if !hotkey.matches(&pressed) {
                    *already = false;
                }
            }
            _ => {}
        }
    })
    .map_err(|error| format!("global hotkey listener failed: {error:?}"))
}
fn perform_clipboard_action(
    config: &Config,
    inferer: &LargeZhInferer,
    renderer: &Renderer,
) -> Result<AppResult, String> {
    let started = Instant::now();
    log_event("clipboard: action begin");

    let mut clipboard = Clipboard::new().map_err(|error| format!("剪贴板初始化失败: {error}"))?;
    let mut enigo = Enigo::new(&enigo::Settings::default())
        .map_err(|error| format!("输入模拟初始化失败: {error}"))?;

    log_event(format!(
        "clipboard: init after {} ms",
        started.elapsed().as_millis()
    ));

    clipboard
        .set_text("")
        .map_err(|error| format!("清空剪贴板失败: {error}"))?;
    simulate_select_all_and_copy(&mut enigo).map_err(|error| format!("输入模拟失败: {error}"))?;
    let content = wait_for_clipboard_text(&mut clipboard, CLIPBOARD_COPY_TIMEOUT)?;
    log_event(format!(
        "clipboard: copied text after {} ms",
        started.elapsed().as_millis()
    ));

    let category = if config.infer_enabled {
        inferer
            .infer(&content, config.form)
            .unwrap_or_else(|_| config.default_emotion.as_str())
            .to_string()
    } else {
        config.default_emotion.clone()
    };
    log_event(format!(
        "infer: done after {} ms",
        started.elapsed().as_millis()
    ));

    let png = renderer
        .render_png(
            &content,
            &category,
            config.form,
            config.image_size,
            config.font_size,
        )
        .map_err(|error| format!("渲染失败: {error}"))?;

    log_event(format!(
        "render: done after {} ms",
        started.elapsed().as_millis()
    ));

    let image = load_color_image(&png).ok();
    clipboard
        .set_image(clipboard_image_from_png(&png)?)
        .map_err(|error| format!("写入图片到剪贴板失败: {error}"))?;
    simulate_select_all_and_paste(&mut enigo).map_err(|error| format!("输入模拟失败: {error}"))?;
    log_event(format!(
        "paste: done after {} ms",
        started.elapsed().as_millis()
    ));
    thread::sleep(PASTE_BEFORE_ENTER_DELAY);
    log_event(format!(
        "paste: waited {} ms before enter",
        PASTE_BEFORE_ENTER_DELAY.as_millis()
    ));
    press_key(&mut enigo, EnigoKey::Return).map_err(|error| format!("输入模拟失败: {error}"))?;

    log_event(format!(
        "enter: sent after {} ms",
        started.elapsed().as_millis()
    ));

    Ok(AppResult {
        text: content,
        category,
        image,
    })
}

fn record_hotkey_if_armed(
    recording_keys: &Arc<Mutex<bool>>,
    pressed: &HashSet<Key>,
    key: Key,
) -> Option<String> {
    let mut recording = recording_keys.lock().ok()?;
    if !*recording {
        return None;
    }

    let key_name = display_trigger_key(key)?;
    *recording = false;
    drop(recording);

    let mut parts = Vec::new();
    if pressed.contains(&Key::ControlLeft) || pressed.contains(&Key::ControlRight) {
        parts.push("Ctrl");
    }
    if pressed.contains(&Key::ShiftLeft) || pressed.contains(&Key::ShiftRight) {
        parts.push("Shift");
    }
    if pressed.contains(&Key::Alt) || pressed.contains(&Key::AltGr) {
        parts.push("Alt");
    }
    if pressed.contains(&Key::MetaLeft) || pressed.contains(&Key::MetaRight) {
        parts.push("Meta");
    }
    parts.push(key_name);
    Some(parts.join("+"))
}

fn display_trigger_key(key: Key) -> Option<&'static str> {
    match key {
        Key::KeyA => Some("A"),
        Key::KeyB => Some("B"),
        Key::KeyC => Some("C"),
        Key::KeyD => Some("D"),
        Key::KeyE => Some("E"),
        Key::KeyF => Some("F"),
        Key::KeyG => Some("G"),
        Key::KeyH => Some("H"),
        Key::KeyI => Some("I"),
        Key::KeyJ => Some("J"),
        Key::KeyK => Some("K"),
        Key::KeyL => Some("L"),
        Key::KeyM => Some("M"),
        Key::KeyN => Some("N"),
        Key::KeyO => Some("O"),
        Key::KeyP => Some("P"),
        Key::KeyQ => Some("Q"),
        Key::KeyR => Some("R"),
        Key::KeyS => Some("S"),
        Key::KeyT => Some("T"),
        Key::KeyU => Some("U"),
        Key::KeyV => Some("V"),
        Key::KeyW => Some("W"),
        Key::KeyX => Some("X"),
        Key::KeyY => Some("Y"),
        Key::KeyZ => Some("Z"),
        Key::Return => Some("Enter"),
        _ => None,
    }
}

fn wait_for_hotkey_release(pressed_keys: &Arc<Mutex<HashSet<Key>>>, hotkey: &Hotkey) -> Duration {
    let started = Instant::now();
    let deadline = Instant::now() + HOTKEY_RELEASE_TIMEOUT;
    while Instant::now() < deadline {
        let is_pressed = {
            let pressed = pressed_keys.lock().unwrap();
            hotkey.any_part_pressed(&pressed)
        };
        if !is_pressed {
            break;
        }
        thread::sleep(INPUT_SETTLE_DELAY);
    }
    started.elapsed()
}

fn wait_for_clipboard_text(clipboard: &mut Clipboard, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(content) = clipboard.get_text() {
            if !content.trim().is_empty() {
                return Ok(content);
            }
        }
        thread::sleep(INPUT_SETTLE_DELAY);
    }

    Err("复制后剪贴板内容仍为空，无法处理".to_string())
}

fn load_color_image(png_bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let image =
        image::load_from_memory(png_bytes).map_err(|error| format!("解码 PNG 失败: {error}"))?;
    let image = image.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        image.as_flat_samples().as_slice(),
    ))
}

fn clipboard_image_from_png(png_bytes: &[u8]) -> Result<ImageData<'static>, String> {
    let image =
        image::load_from_memory(png_bytes).map_err(|error| format!("解码 PNG 失败: {error}"))?;
    let image = image.to_rgba8();
    Ok(ImageData {
        width: image.width() as usize,
        height: image.height() as usize,
        bytes: Cow::Owned(image.into_raw()),
    })
}

fn key_with_retry(
    enigo: &mut Enigo,
    key: EnigoKey,
    direction: Direction,
    context: &str,
) -> Result<(), String> {
    let mut last_error = None;
    for attempt in 1..=INPUT_RETRY_ATTEMPTS {
        match enigo.key(key, direction) {
            Ok(()) => return Ok(()),
            Err(error) => {
                let error = error.to_string();
                log_event(format!(
                    "input: {context} attempt {attempt}/{INPUT_RETRY_ATTEMPTS} failed: {error}"
                ));
                last_error = Some(error);
                thread::sleep(INPUT_RETRY_DELAY);
            }
        }
    }

    let error = last_error.unwrap_or_else(|| "unknown input error".to_string());
    if error.contains("UIPI") || error.contains("blocked") {
        return Err(format!(
            "{context}: {error}; Windows UIPI 拦截了模拟输入。请让 anan_gui 和目标窗口使用相同权限级别，通常是把 anan_gui 也以管理员身份运行，或不要用管理员权限运行目标应用"
        ));
    }

    Err(format!("{context}: {error}"))
}

fn press_key(enigo: &mut Enigo, key: EnigoKey) -> Result<(), String> {
    key_with_retry(enigo, key, Direction::Press, "按键按下失败")?;
    key_with_retry(enigo, key, Direction::Release, "按键释放失败")
}

fn shortcut(enigo: &mut Enigo, modifier: EnigoKey, key: EnigoKey) -> Result<(), String> {
    key_with_retry(enigo, modifier, Direction::Press, "快捷键修饰键按下失败")?;
    thread::sleep(INPUT_SETTLE_DELAY);

    let key_result = key_with_retry(enigo, key, Direction::Click, "快捷键按键点击失败");
    thread::sleep(INPUT_SETTLE_DELAY);

    let release_result =
        key_with_retry(enigo, modifier, Direction::Release, "快捷键修饰键释放失败");

    key_result.and(release_result)
}
fn simulate_select_all_and_copy(enigo: &mut Enigo) -> Result<(), String> {
    let modifier = if cfg!(target_os = "macos") {
        EnigoKey::Meta
    } else {
        EnigoKey::Control
    };
    shortcut(enigo, modifier, EnigoKey::Unicode('a'))?;
    thread::sleep(INPUT_SETTLE_DELAY);
    shortcut(enigo, modifier, EnigoKey::Unicode('c'))?;
    Ok(())
}

fn simulate_select_all_and_paste(enigo: &mut Enigo) -> Result<(), String> {
    let modifier = if cfg!(target_os = "macos") {
        EnigoKey::Meta
    } else {
        EnigoKey::Control
    };
    shortcut(enigo, modifier, EnigoKey::Unicode('a'))?;
    thread::sleep(INPUT_SETTLE_DELAY);
    shortcut(enigo, modifier, EnigoKey::Unicode('v'))?;
    Ok(())
}

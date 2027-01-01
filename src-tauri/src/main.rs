#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod logic;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use file2qr_core::encode::{EcLevel, fragment::generate_qr_image};
use file2qr_core::service::{self, OutputDir};
use logic::{Analysis, DecodeOutcome};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;

/// QR 表示画面が参照する、直近の生成結果
#[derive(Default)]
struct Generated(Mutex<Option<QrSet>>);

#[derive(Clone)]
struct QrSet {
    id: u64,
    fragments: Vec<String>,
    ec_level: EcLevel,
}

#[derive(Serialize)]
struct QrInfo {
    id: u64,
    total: usize,
    default_scale: u32,
}

#[derive(Serialize)]
struct LevelInfo {
    label: &'static str,
    max_bytes: usize,
}

#[tauri::command]
fn ec_levels() -> Vec<LevelInfo> {
    EcLevel::all()
        .iter()
        .map(|l| LevelInfo { label: l.label(), max_bytes: l.max_bytes() })
        .collect()
}

// ウィンドウ生成は async コマンドで行う (同期コマンドだと Windows で固まる)
#[tauri::command]
async fn generate(
    app: AppHandle,
    state: State<'_, Generated>,
    file_path: Option<String>,
    text: Option<String>,
    compress: bool,
    ec_level: String,
) -> Result<(), String> {
    let ec_level = logic::parse_level(&ec_level)?;
    let fragments = service::make_fragments(
        file_path.as_deref(),
        text.as_deref(),
        compress,
        ec_level,
    )?;
    {
        let mut current = state.0.lock().map_err(|e| e.to_string())?;
        let id = current.as_ref().map_or(1, |s| s.id + 1);
        *current = Some(QrSet { id, fragments, ec_level });
    }
    if let Some(window) = app.get_webview_window("qr") {
        window.emit("qr-updated", ()).map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    } else {
        WebviewWindowBuilder::new(
            &app,
            "qr",
            WebviewUrl::App("qr.html".into()),
        )
        .title("File2QR - QRコード表示")
        .inner_size(1100.0, 850.0)
        .build()
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn current_set(state: &State<'_, Generated>) -> Result<QrSet, String> {
    state
        .0
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "QRコードがありません".to_string())
}

#[tauri::command]
fn qr_info(state: State<'_, Generated>) -> Result<QrInfo, String> {
    let set = current_set(&state)?;
    let default_scale = std::env::var("FILE2QR_SCALE")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(2)
        .clamp(1, 8);
    Ok(QrInfo { id: set.id, total: set.fragments.len(), default_scale })
}

/// index 番目の QR コードを PNG の data URL で返す
#[tauri::command]
async fn qr_image(
    state: State<'_, Generated>,
    index: usize,
    scale: u32,
) -> Result<String, String> {
    let (fragment, ec_level) = {
        let guard = state.0.lock().map_err(|e| e.to_string())?;
        let set = guard.as_ref().ok_or("QRコードがありません")?;
        let fragment = set.fragments.get(index).ok_or("範囲外の番号です")?;
        (fragment.clone(), set.ec_level)
    };
    // 拡大率 8 × DPI 400% を上限とする
    let img = generate_qr_image(&fragment, ec_level, scale.clamp(1, 32))?;
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(png.into_inner())))
}

#[tauri::command]
async fn pick_files(app: AppHandle, multiple: bool) -> Vec<String> {
    let dialog = app.dialog().file();
    let picked = if multiple {
        dialog.blocking_pick_files().unwrap_or_default()
    } else {
        dialog.blocking_pick_file().into_iter().collect()
    };
    picked
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .map(|p| p.to_string_lossy().to_string())
        .collect()
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    let folder = app.dialog().file().blocking_pick_folder()?;
    Some(folder.into_path().ok()?.to_string_lossy().to_string())
}

#[tauri::command]
async fn analyze(files: Vec<String>) -> Analysis {
    logic::analyze(&files)
}

fn output_path(
    app: &AppHandle,
    output: &OutputDir,
    files: &[String],
) -> Result<PathBuf, String> {
    let dir = output.resolve(files, app.path().download_dir().ok())?;
    Ok(if dir.as_os_str().is_empty() { PathBuf::from(".") } else { dir })
}

#[tauri::command]
async fn decode(
    app: AppHandle,
    files: Vec<String>,
    hashes: Vec<String>,
    output: OutputDir,
) -> Result<DecodeOutcome, String> {
    let dir = output_path(&app, &output, &files)?;
    Ok(logic::decode_selected(&files, &hashes, &dir))
}

#[tauri::command]
fn open_folder(
    app: AppHandle,
    files: Vec<String>,
    output: OutputDir,
) -> Result<(), String> {
    let dir = output_path(&app, &output, &files)?;
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Generated::default())
        .invoke_handler(tauri::generate_handler![
            ec_levels,
            generate,
            qr_info,
            qr_image,
            pick_files,
            pick_folder,
            analyze,
            decode,
            open_folder
        ])
        // メイン画面を閉じたら QR 画面も含めて終了する
        .on_window_event(|window, event| {
            if window.label() == "main"
                && matches!(event, tauri::WindowEvent::Destroyed)
            {
                window.app_handle().exit(0);
            }
        })
        .run(tauri::generate_context!())
        .expect("Tauri アプリの起動に失敗しました");
}

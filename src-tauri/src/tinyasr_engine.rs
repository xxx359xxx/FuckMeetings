use base64::Engine;
use flate2::read::GzDecoder;
use std::{io::Read, path::{Path, PathBuf}, sync::{Mutex, OnceLock}};
use tauri::{ipc::Channel, Manager};
use crate::local_models::{download, valid, InstallProgress};
use crate::tinyasr_core::{pcm16_wav, recognize};

const REV: &str = "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239";
const MODEL: (&str, u64, &str) = ("en-ru-uk.tzf.gz", 33400935, "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53");
const VAD: (&str, u64, &str) = ("silero_vad.onnx.gz", 1936861, "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13");
static MODELS: OnceLock<Mutex<Option<tinyasr::Models>>> = OnceLock::new();

fn directory(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("tinyasr").join(REV))
}
fn check(dir: &Path) -> bool {
    [MODEL, VAD].iter().all(|(name, size, hash)| valid(&dir.join(name), *size, hash))
}

#[tauri::command]
pub async fn tinyasr_installed(app: tauri::AppHandle) -> Result<bool, String> {
    let dir = directory(&app)?;
    tauri::async_runtime::spawn_blocking(move || check(&dir)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_tinyasr(app: tauri::AppHandle, on_progress: Channel<InstallProgress>) -> Result<(), String> {
    let dir = directory(&app)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, size, hash) in [MODEL, VAD] {
        let url = format!("https://huggingface.co/TelegramMessenger/TinyASR/resolve/{REV}/models/{name}");
        download(&url, &dir.join(name), size, hash, name, &on_progress).await?;
    }
    Ok(())
}

fn decompress(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    GzDecoder::new(file).take(256 * 1024 * 1024).read_to_end(&mut data).map_err(|e| e.to_string())?;
    Ok(data)
}

#[tauri::command]
pub async fn transcribe_tinyasr(app: tauri::AppHandle, data: String, language: String, timestamps: bool) -> Result<String, String> {
    let dir = directory(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
        let pcm = pcm16_wav(&bytes)?;
        let mut cache = MODELS.get_or_init(|| Mutex::new(None)).lock().map_err(|_| "TinyASR: ошибка состояния модели".to_string())?;
        if cache.is_none() {
            if !check(&dir) { return Err("Скачайте и примените TinyASR в настройках транскрибатора.".into()); }
            let asr = decompress(&dir.join(MODEL.0))?;
            let vad = decompress(&dir.join(VAD.0))?;
            let mut models = tinyasr::Models::load(tinyasr::Files { asr: &asr, vad: &vad }).map_err(str::to_string)?;
            models.set_threads(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(4));
            *cache = Some(models);
        }
        recognize(cache.as_ref().unwrap(), &pcm, &language, timestamps)
    }).await.map_err(|e| e.to_string())?
}

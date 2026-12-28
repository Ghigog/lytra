//! Downloads the separation model, once.
//!
//! Hybrid Transformer Demucs by Meta, converted to Core ML by
//! <https://huggingface.co/dexxdean/htdemucs-coreml>.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

const BASE: &str = "https://huggingface.co/dexxdean/htdemucs-coreml/resolve/8b4d48132d579d5aa53fb0569de605c64318a2af/HTDemucs_CoreML_FP16.mlpackage/";
const NAME: &str = "htdemucs-8b4d4813.mlpackage";

struct Part {
    path: &'static str,
    bytes: u64,
    sha256: &'static str,
}

const PARTS: [Part; 3] = [
    Part {
        path: "Manifest.json",
        bytes: 617,
        sha256: "14606502456a841e914dd1231cefd357eaf4cf3e2e7323c939543ab49f661b4c",
    },
    Part {
        path: "Data/com.apple.CoreML/model.mlmodel",
        bytes: 42_887_847,
        sha256: "307ddf24af60111ba821d4ad6bf2d1d987d6531ca2f487b6a95ec16a16a9c644",
    },
    Part {
        path: "Data/com.apple.CoreML/weights/weight.bin",
        bytes: 190_099_328,
        sha256: "efab790ad07d93faeb5a19b6e1eedad8c37ad351563a891a153fce307811c099",
    },
];

/// Size of the download.
pub const MODEL_BYTES: u64 = PARTS[0].bytes + PARTS[1].bytes + PARTS[2].bytes;

/// The model's path, after downloading it if needed. `None` if it stopped being
/// wanted. A partly finished download is never mistaken for the model.
pub fn ensure(
    dir: &Path,
    wanted: &dyn Fn() -> bool,
    progress: &dyn Fn(u8),
) -> Result<Option<PathBuf>, String> {
    let model = dir.join(NAME);
    if model.is_dir() {
        return Ok(Some(model));
    }
    let failed = |e: &dyn std::fmt::Display| format!("Could not save the vocal remover: {e}");
    let partial = dir.join(format!("{NAME}.partial"));
    let _ = fs::remove_dir_all(&partial);

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(3600)))
        .build()
        .into();
    let mut done = 0;
    let mut shown = None;
    for part in &PARTS {
        let target = partial.join(part.path);
        fs::create_dir_all(target.parent().expect("inside a folder")).map_err(|e| failed(&e))?;
        let mut file = File::create(&target).map_err(|e| failed(&e))?;
        let network = |e: &dyn std::fmt::Display| format!("Could not download the model: {e}");
        let mut response = agent
            .get(format!("{BASE}{}", part.path))
            .call()
            .map_err(|e| network(&e))?;
        let mut body = response.body_mut().with_config().limit(u64::MAX).reader();
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 1 << 16];
        loop {
            if !wanted() {
                let _ = fs::remove_dir_all(&partial);
                return Ok(None);
            }
            let count = body.read(&mut buffer).map_err(|e| network(&e))?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
            file.write_all(&buffer[..count]).map_err(|e| failed(&e))?;
            done += count as u64;
            let percent = (done * 100 / MODEL_BYTES).min(100) as u8;
            if shown != Some(percent) {
                shown = Some(percent);
                progress(percent);
            }
        }
        if format!("{:x}", hash.finalize()) != part.sha256 {
            let _ = fs::remove_dir_all(&partial);
            return Err("The downloaded model is damaged. Try again.".into());
        }
    }
    fs::rename(&partial, &model).map_err(|e| failed(&e))?;
    Ok(Some(model))
}

#[cfg(all(test, unix))]
pub fn pretend_downloaded(dir: &Path) {
    fs::create_dir_all(dir.join(NAME)).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "downloads 233 MB"]
    fn downloads_the_model() {
        let dir = std::env::var_os("LYTRA_MODEL_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("lytra-model"));
        let model = ensure(&dir, &|| true, &|_| {}).unwrap().unwrap();
        for part in &PARTS {
            assert_eq!(
                fs::metadata(model.join(part.path)).unwrap().len(),
                part.bytes
            );
        }
        println!("{}", model.display());
    }
}

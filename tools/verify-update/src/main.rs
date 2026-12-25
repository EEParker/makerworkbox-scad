//! Verify staged artifacts against the key compiled into the desktop app.
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use std::{env, fs};

fn decode(text: &str) -> Result<String, Box<dyn std::error::Error>> {
    Ok(String::from_utf8(STANDARD.decode(text.trim())?)?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config: serde_json::Value = serde_json::from_str(include_str!("../../../desktop/tauri.conf.json"))?;
    let key = PublicKey::decode(&decode(config["plugins"]["updater"]["pubkey"].as_str().ok_or("Missing key")?)?)?;
    let version = concat!("version:", env!("CARGO_PKG_VERSION"));
    if env::args().len() < 2 {
        return Err("Supply at least one artifact".into());
    }
    for path in env::args().skip(1) {
        let signature = Signature::decode(&decode(&fs::read_to_string(format!("{path}.sig"))?)?)?;
        key.verify(&fs::read(&path)?, &signature, true)?;
        if !signature.trusted_comment().split('\t').any(|field| field == version) {
            return Err(format!("Expected {version} for {path}").into());
        }
        let name = std::path::Path::new(&path).file_name().and_then(|s| s.to_str()).ok_or("Missing filename")?;
        if !signature.trusted_comment().split('\t').any(|field| field.strip_prefix("file:") == Some(name)) {
            return Err(format!("Signature was created for a different file than {name}").into());
        }
        println!("Verified {path} ({version})");
    }
    Ok(())
}

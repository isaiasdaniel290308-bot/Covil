//! Conta 100% local. Nada vai para servidor nenhum.
//!
//! O arquivo da conta (`*.covil`) guarda sua chave de identidade Ed25519,
//! seu perfil, configurações, os Covis que você hospeda e os convites salvos.
//! Com senha, o arquivo inteiro é cifrado com XChaCha20-Poly1305 usando uma
//! chave derivada por Argon2id — sem a senha, ele é só ruído.

use crate::protocol::{ChatMessage, CustomEmoji, Profile, UserKey};
use crate::theme::Theme;
use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use ed25519_dalek::SigningKey;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AudioSettings {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub input_gain: f32,
    pub output_volume: f32,
    pub push_to_talk: bool,
    /// Código de tecla virtual do Windows (ex.: 0x56 = V, 0x14 = Caps Lock).
    pub ptt_key: u32,
    pub vad_threshold: f32,
    pub noise_gate: bool,
    /// Qualidade da voz em kbps (Discord grátis = 64; aqui vai até 256).
    pub bitrate_kbps: u32,
    pub soundboard_volume: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            input_device: None,
            output_device: None,
            input_gain: 1.0,
            output_volume: 1.0,
            push_to_talk: false,
            ptt_key: 0x56,
            vad_threshold: 0.015,
            noise_gate: true,
            bitrate_kbps: 96,
            soundboard_volume: 0.6,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoundClip {
    pub name: String,
    pub emoji: String,
    /// Áudio mono 48 kHz em f32 (já convertido ao importar).
    pub samples: Vec<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostedRoom {
    pub name: String,
    /// Chave secreta da identidade de rede (Iroh) deste Covil.
    #[serde(default = "crate::invite::new_secret")]
    pub net_secret: [u8; 32],
    pub secret: [u8; 16],
    pub history: Vec<ChatMessage>,
    pub emojis: Vec<CustomEmoji>,
    pub next_msg_id: u64,
    pub keep_history: bool,
    /// Chaves banidas pelo anfitrião.
    pub banned: Vec<UserKey>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedInvite {
    pub name: String,
    pub invite: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Vault {
    pub username: String,
    pub secret_key: [u8; 32],
    pub profile: Profile,
    pub theme: Theme,
    pub audio: AudioSettings,
    pub rooms: Vec<HostedRoom>,
    pub invites: Vec<SavedInvite>,
    pub soundboard: Vec<SoundClip>,
    /// Volume individual por amigo (chave -> 0.0..=2.0).
    pub user_volumes: Vec<(UserKey, f32)>,
    pub piik_path: Option<String>,
    /// Já viu o guia de boas-vindas?
    #[serde(default)]
    pub seen_guide: bool,
    /// Volume do bot de música só para você (0.0..=2.0).
    #[serde(default = "default_music_volume")]
    pub music_volume: f32,
    /// Versão da interface já aplicada (para migrar o tema padrão).
    #[serde(default)]
    pub ui_v: u8,
}

fn default_music_volume() -> f32 {
    0.7
}

impl Vault {
    pub fn new(username: &str) -> Self {
        let mut sk = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut sk);
        let profile = Profile {
            display_name: username.to_string(),
            ..Profile::default()
        };
        Self {
            username: username.to_string(),
            secret_key: sk,
            profile,
            theme: Theme::default(),
            audio: AudioSettings::default(),
            rooms: Vec::new(),
            invites: Vec::new(),
            soundboard: Vec::new(),
            user_volumes: Vec::new(),
            piik_path: None,
            seen_guide: false,
            music_volume: default_music_volume(),
            ui_v: 2,
        }
    }

    pub fn signing_key(&self) -> SigningKey {
        SigningKey::from_bytes(&self.secret_key)
    }

    pub fn public_key(&self) -> UserKey {
        self.signing_key().verifying_key().to_bytes()
    }

    pub fn user_volume(&self, key: &UserKey) -> f32 {
        self.user_volumes
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| *v)
            .unwrap_or(1.0)
    }

    pub fn set_user_volume(&mut self, key: UserKey, v: f32) {
        if let Some(e) = self.user_volumes.iter_mut().find(|(k, _)| *k == key) {
            e.1 = v;
        } else {
            self.user_volumes.push((key, v));
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    username: String,
    encrypted: bool,
    salt: String,
    nonce: String,
    data: String,
}

pub fn data_dir() -> PathBuf {
    if let Ok(p) = std::env::var("COVIL_DATA_DIR") {
        return PathBuf::from(p);
    }
    directories::ProjectDirs::from("app", "Covil", "Covil")
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("covil-data"))
}

pub fn accounts_dir() -> PathBuf {
    data_dir().join("contas")
}

pub fn list_accounts() -> Vec<(String, PathBuf, bool)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(accounts_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("covil") {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    if let Ok(env) = serde_json::from_str::<Envelope>(&text) {
                        out.push((env.username, p, env.encrypted));
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

fn derive_key(password: &str, salt: &[u8]) -> Result<[u8; 32]> {
    let mut key = [0u8; 32];
    // Argon2id, 64 MiB, 3 passadas: lento para quem tenta adivinhar a senha.
    let params = argon2::Params::new(64 * 1024, 3, 1, Some(32)).map_err(|e| anyhow!("{e}"))?;
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| anyhow!("{e}"))?;
    Ok(key)
}

fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        "conta".into()
    } else {
        s
    }
}

pub fn account_path(username: &str) -> PathBuf {
    accounts_dir().join(format!("{}.covil", sanitize(username)))
}

pub fn save(vault: &Vault, password: Option<&str>, path: &Path) -> Result<()> {
    let plain = serde_json::to_vec(vault)?;
    let env = match password.filter(|p| !p.is_empty()) {
        Some(pw) => {
            let mut salt = [0u8; 16];
            let mut nonce = [0u8; 24];
            rand::rngs::OsRng.fill_bytes(&mut salt);
            rand::rngs::OsRng.fill_bytes(&mut nonce);
            let key = derive_key(pw, &salt)?;
            let cipher = XChaCha20Poly1305::new((&key).into());
            let ct = cipher
                .encrypt(XNonce::from_slice(&nonce), plain.as_ref())
                .map_err(|_| anyhow!("falha ao cifrar"))?;
            Envelope {
                format: "covil-conta-1".into(),
                username: vault.username.clone(),
                encrypted: true,
                salt: B64.encode(salt),
                nonce: B64.encode(nonce),
                data: B64.encode(ct),
            }
        }
        None => Envelope {
            format: "covil-conta-1".into(),
            username: vault.username.clone(),
            encrypted: false,
            salt: String::new(),
            nonce: String::new(),
            data: B64.encode(&plain),
        },
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Grava num arquivo temporário e troca: nunca corrompe a conta.
    let tmp = path.with_extension("covil.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&env)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load(path: &Path, password: Option<&str>) -> Result<Vault> {
    let text = std::fs::read_to_string(path).context("não consegui ler a conta")?;
    let env: Envelope = serde_json::from_str(&text).context("arquivo de conta inválido")?;
    let plain = if env.encrypted {
        let pw = password
            .filter(|p| !p.is_empty())
            .ok_or_else(|| anyhow!("essa conta tem senha"))?;
        let salt = B64.decode(&env.salt)?;
        let nonce = B64.decode(&env.nonce)?;
        if nonce.len() != 24 {
            bail!("arquivo de conta corrompido");
        }
        let key = derive_key(pw, &salt)?;
        let cipher = XChaCha20Poly1305::new((&key).into());
        cipher
            .decrypt(XNonce::from_slice(&nonce), B64.decode(&env.data)?.as_ref())
            .map_err(|_| anyhow!("senha incorreta"))?
    } else {
        B64.decode(&env.data)?
    };
    Ok(serde_json::from_slice(&plain)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_with_password() {
        let dir = std::env::temp_dir().join(format!("covil-test-{}", rand::random::<u32>()));
        let path = dir.join("a.covil");
        let v = Vault::new("teste");
        save(&v, Some("senha forte"), &path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("Jogador") && !raw.contains("display_name"));
        assert!(load(&path, Some("errada")).is_err());
        let back = load(&path, Some("senha forte")).unwrap();
        assert_eq!(back.public_key(), v.public_key());
        std::fs::remove_dir_all(dir).ok();
    }
}

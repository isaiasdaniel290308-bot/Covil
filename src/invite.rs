//! Convites e rede integrada (Iroh).
//!
//! O Covil traz a própria rede P2P embutida (biblioteca Iroh, em Rust): cada
//! Covil tem uma identidade criptográfica (chave pública Ed25519). O convite
//! leva essa identidade, e a conexão só é aceita se do outro lado estiver
//! quem tem a chave secreta correspondente — ninguém consegue se passar pelo
//! anfitrião. O Iroh tenta uma conexão direta (furando o NAT, como o
//! Tailscale) e, se não der, usa um servidor de retransmissão que só repassa
//! pacotes cifrados, sem conseguir ler nada.

use anyhow::{anyhow, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64U, Engine};
use iroh::endpoint::{presets, QuicTransportConfig};
use iroh::{Endpoint, EndpointAddr, PublicKey, RelayMode, RelayUrl, SecretKey, TransportAddr};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::time::Duration;

const PREFIX: &str = "covil2-";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Invite {
    pub room_name: String,
    /// Identidade (chave pública) do Covil.
    pub host_id: [u8; 32],
    /// Servidor de retransmissão "de casa" do anfitrião, para achar o caminho mais rápido.
    pub relay: Option<String>,
    /// Endereços diretos conhecidos ("ip:porta"): rede local e internet.
    pub addrs: Vec<String>,
    pub secret: [u8; 16],
}

impl Invite {
    pub fn encode(&self) -> String {
        let bytes = postcard::to_stdvec(self).expect("serializa");
        format!("{PREFIX}{}", B64U.encode(bytes))
    }

    pub fn decode(code: &str) -> Result<Self> {
        let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        if code.starts_with("covil1-") {
            return Err(anyhow!(
                "esse convite é da versão antiga do Covil; peça um novo ao anfitrião"
            ));
        }
        let body = code
            .strip_prefix(PREFIX)
            .ok_or_else(|| anyhow!("isso não parece um convite do Covil"))?;
        let bytes = B64U.decode(body).context("convite corrompido")?;
        postcard::from_bytes(&bytes).context("convite corrompido")
    }

    pub fn fingerprint(&self) -> String {
        fingerprint_words(&self.host_id)
    }

    pub fn endpoint_addr(&self) -> Result<EndpointAddr> {
        let id = PublicKey::from_bytes(&self.host_id).map_err(|_| anyhow!("convite corrompido"))?;
        let mut addrs: Vec<TransportAddr> = Vec::new();
        if let Some(r) = &self.relay {
            if let Ok(url) = r.parse::<RelayUrl>() {
                addrs.push(TransportAddr::Relay(url));
            }
        }
        for a in &self.addrs {
            if let Ok(sa) = a.parse::<SocketAddr>() {
                addrs.push(TransportAddr::Ip(sa));
            }
        }
        Ok(EndpointAddr::from_parts(id, addrs))
    }

    pub fn from_endpoint(room_name: &str, addr: &EndpointAddr, secret: [u8; 16]) -> Self {
        Invite {
            room_name: room_name.to_string(),
            host_id: *addr.id.as_bytes(),
            relay: addr.relay_urls().next().map(|u| u.to_string()),
            addrs: addr.ip_addrs().map(|a| a.to_string()).collect(),
            secret,
        }
    }
}

/// Código legível para conferir por voz/mensagem com o amigo.
pub fn fingerprint_words(id: &[u8; 32]) -> String {
    hex::encode(&id[..8])
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap().to_uppercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Como a rede se comporta. `Internet` usa os servidores públicos do Iroh para
/// descoberta e retransmissão; `LocalOnly` só conexões diretas (usado nos testes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetMode {
    Internet,
    #[allow(dead_code)]
    LocalOnly,
}

pub fn net_mode() -> NetMode {
    #[cfg(test)]
    {
        NetMode::LocalOnly
    }
    #[cfg(not(test))]
    {
        if std::env::var("COVIL_LOCAL_ONLY").is_ok() {
            NetMode::LocalOnly
        } else {
            NetMode::Internet
        }
    }
}

fn transport() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .keep_alive_interval(Duration::from_secs(4))
        .max_idle_timeout(Some(Duration::from_secs(25).try_into().unwrap()))
        .datagram_receive_buffer_size(Some(1 << 20))
        .build()
}

pub async fn bind(secret: Option<[u8; 32]>, mode: NetMode) -> Result<Endpoint> {
    let builder = match mode {
        NetMode::Internet => Endpoint::builder(presets::N0),
        NetMode::LocalOnly => Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled),
    };
    let key = match secret {
        Some(s) => SecretKey::from_bytes(&s),
        None => SecretKey::generate(),
    };
    builder
        .secret_key(key)
        .alpns(vec![crate::protocol::ALPN.to_vec()])
        .transport_config(transport())
        .bind()
        .await
        .map_err(|e| anyhow!("não consegui abrir a rede: {e}"))
}

pub fn new_secret() -> [u8; 32] {
    SecretKey::generate().to_bytes()
}

#[allow(dead_code)]
pub fn public_of(secret: &[u8; 32]) -> [u8; 32] {
    *SecretKey::from_bytes(secret).public().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invite_roundtrip() {
        let i = Invite {
            room_name: "Galera".into(),
            host_id: public_of(&new_secret()),
            relay: Some("https://use1-1.relay.n0.iroh.iroh.link./".into()),
            addrs: vec!["192.168.0.10:47474".into()],
            secret: [9; 16],
        };
        let code = i.encode();
        assert!(code.starts_with("covil2-"));
        let back = Invite::decode(&format!(" {code}\n")).unwrap();
        assert_eq!(back, i);
        assert!(back.endpoint_addr().is_ok());
        assert!(Invite::decode("discord.gg/abc").is_err());
        assert!(Invite::decode("covil1-abc")
            .unwrap_err()
            .to_string()
            .contains("antiga"));
    }
}

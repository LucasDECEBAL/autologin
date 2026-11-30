//! Petit client HTTP partage par les services T3.
//!
//! Toutes les requetes passent par un agent `ureq` epingle, avec un delai global
//! et un statut HTTP expose : le client des releases doit pouvoir distinguer un
//! rate limit (403/429) d'une panne reseau. Aucun secret n'est ecrit dans les
//! erreurs.

use std::collections::BTreeMap;
use std::time::Duration;

/// Limite de lecture d'un paquet binaire.
///
/// `ureq` plafonne par defaut a 10 Mio, ce qui est plus petit que l'archive
/// Linux et l'installeur Windows. Les mises a jour y perdent donc leur paquet.
pub const DOWNLOAD_LIMIT: u64 = 256 * 1024 * 1024;

/// Reponse textuelle d'une requete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

impl Response {
    /// Statut 2xx.
    #[must_use]
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Rate limit GitHub.
    #[must_use]
    pub fn rate_limited(&self) -> bool {
        self.status == 403 || self.status == 429
    }
}

/// Client HTTP.
#[derive(Debug, Clone)]
pub struct Http {
    agent: ureq::Agent,
}

impl Http {
    /// Agent avec un delai global.
    #[must_use]
    pub fn new(timeout: Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .build();
        Self {
            agent: config.into(),
        }
    }

    /// Client par defaut des services (10 secondes).
    #[must_use]
    pub fn default_client() -> Self {
        Self::new(Duration::from_secs(10))
    }

    /// Requete GET textuelle.
    pub fn get(&self, url: &str, accept: &str, user_agent: &str) -> Result<Response, String> {
        let mut response = self
            .agent
            .get(url)
            .header("Accept", accept)
            .header("User-Agent", user_agent)
            .call()
            .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| error.to_string())?;
        Ok(Response { status, body })
    }

    /// Requete GET binaire.
    pub fn get_bytes(
        &self,
        url: &str,
        accept: &str,
        user_agent: &str,
        limit: u64,
    ) -> Result<(u16, Vec<u8>), String> {
        let mut response = self
            .agent
            .get(url)
            .header("Accept", accept)
            .header("User-Agent", user_agent)
            .call()
            .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|error| error.to_string())?;
        Ok((status, body))
    }

    /// Requete POST JSON, sans corps de reponse lu.
    pub fn post_json(
        &self,
        url: &str,
        body: &str,
        headers: &BTreeMap<String, String>,
    ) -> Result<u16, String> {
        let mut request = self
            .agent
            .post(url)
            .header("Content-Type", "application/json");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request.send(body).map_err(|error| error.to_string())?;
        Ok(response.status().as_u16())
    }
}

#[cfg(test)]
mod tests {
    use super::{DOWNLOAD_LIMIT, Http};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve(payload: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("ecoute locale");
        let address = listener.local_addr().expect("adresse locale");
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&payload);
        });
        format!("http://{address}/paquet")
    }

    #[test]
    fn lit_un_paquet_plus_gros_que_la_limite_par_defaut() {
        let payload = vec![7_u8; 12 * 1024 * 1024];
        let url = serve(payload.clone());
        let (status, body) = Http::default_client()
            .get_bytes(&url, "application/octet-stream", "test", DOWNLOAD_LIMIT)
            .expect("telechargement");
        assert_eq!(status, 200);
        assert_eq!(body.len(), payload.len());
    }
}

//! A self-hosted server speaking the protocol of Discord, for the TurboCord
//! client: one binary, one SQLite file, one directory of attachments.

mod app;
mod auth;
pub mod check;
pub mod config;
mod db;
mod error;
mod gateway;
mod guild;
mod hub;
mod id;
mod limit;
mod media;
mod member_list;
mod messages;
mod mfa;
mod net;
mod rest;
mod store;
mod voice;

pub mod admin;

use anyhow::Result;
use app::App;
use config::{Config, Urls};
use std::{
    net::{SocketAddr, TcpListener},
    sync::Arc,
};

/// A server whose address is reserved, ready to run.
pub struct Server {
    app: Arc<App>,
    listener: TcpListener,
    redirects: Option<TcpListener>,
    address: SocketAddr,
}

impl Server {
    pub fn bind(config: Config) -> Result<Self> {
        let listener = net::listen(&config)?;
        let address = listener.local_addr()?;
        let redirects = net::listen_for_redirects(&config)?;
        let urls = config.urls(address);
        let voice = voice::Voice::new(net::listen_for_voice(&config, address));
        let app = Arc::new(App::open(config, urls, 0, voice)?);
        voice::calls::repair(&app).map_err(|e| anyhow::anyhow!("calls: {e:?}"))?;
        Ok(Self { app, listener, redirects, address })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The addresses given to clients.
    pub fn urls(&self) -> &Urls {
        &self.app.urls
    }

    /// The same commands as on the command line, on this running server.
    pub fn admin(&self) -> admin::Admin {
        admin::Admin(self.app.clone())
    }

    /// Serves until `shutdown` completes, then lets current requests finish.
    pub async fn run(self, shutdown: impl Future<Output = ()> + Send + 'static) -> Result<()> {
        net::serve(self.app, self.listener, self.redirects, shutdown).await
    }
}

/// Random and easy to copy by hand, about 80 bits strong.
pub fn generate_password() -> String {
    id::code::<16>()
}

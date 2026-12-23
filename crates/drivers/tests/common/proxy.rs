//! A line between a writer and its server that a test can hold or cut.

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Line {
    Open,
    /// What the client sends arrives. What the server answers waits.
    Held,
    Cut,
}

/// Stands between the writer and the server, and can lose or delay an answer.
pub struct Proxy {
    pub port: u16,
    pub line: watch::Sender<Line>,
    task: tokio::task::JoinHandle<()>,
}

impl Proxy {
    /// Listens on a port of this computer and passes everything on to `host` and `port`.
    pub async fn start(host: &str, server_port: u16) -> Self {
        let host = host.to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (line, state) = watch::channel(Line::Open);
        let task = tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let upstream = TcpStream::connect((host.as_str(), server_port))
                    .await
                    .unwrap();
                tokio::spawn(carry(client, upstream, state.clone()));
            }
        });
        Self { port, line, task }
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn carry(client: TcpStream, upstream: TcpStream, mut line: watch::Receiver<Line>) {
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_server, mut to_server) = upstream.into_split();
    let mut cut = line.clone();
    let answers = async {
        let mut buffer = vec![0; 16 * 1024];
        while let Ok(read @ 1..) = from_server.read(&mut buffer).await {
            if *line.wait_for(|line| *line != Line::Held).await.unwrap() == Line::Cut {
                return;
            }
            to_client.write_all(&buffer[..read]).await.unwrap();
        }
    };
    tokio::select! {
        _ = tokio::io::copy(&mut from_client, &mut to_server) => {}
        () = answers => {}
        _ = cut.wait_for(|line| *line == Line::Cut) => {}
    }
}

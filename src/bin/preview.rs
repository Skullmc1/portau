//! Shows the table in an ordinary browser, for working on the page: preview <port>
use portau::table::Table;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

fn main() {
    let port = std::env::args().nth(1).unwrap_or("3090".into());
    // Everything said so far. Each page remembers how far it has heard.
    let said: Arc<(Mutex<Vec<String>>, Condvar)> = Arc::default();
    let out = said.clone();
    let table = Table::new(move |js| {
        out.0.lock().unwrap().push(js);
        out.1.notify_all();
    });
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("port");
    println!("http://127.0.0.1:{port}");
    for stream in listener.incoming().flatten() {
        let (table, said) = (table.clone(), said.clone());
        std::thread::spawn(move || {
            let mut stream = stream;
            let mut r = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut length) = (String::new(), 0);
            let _ = r.read_line(&mut first);
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) <= 2 {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; length];
            let _ = r.read_exact(&mut body);
            let path = first.split(' ').nth(1).unwrap_or("/");
            let (kind, body) = match path {
                "/say" => {
                    table.handle(&String::from_utf8_lossy(&body));
                    ("text/plain", vec![])
                }
                p if p.starts_with("/hear") => {
                    let all = said.0.lock().unwrap();
                    let from = p.rsplit('=').next().and_then(|n| n.parse().ok()).unwrap_or(all.len());
                    let first = !p.contains('=');
                    let all = said.1.wait_timeout_while(all, Duration::from_secs(20), |a| !first && a.len() <= from).unwrap().0;
                    ("text/javascript", format!("{};\nheard={}", all.get(from..).unwrap_or_default().join(";\n"), all.len()).into_bytes())
                }
                p => {
                    let name = p.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("index.html");
                    let kind = if name.ends_with("css") { "text/css" } else if name.ends_with("js") { "text/javascript" } else { "text/html" };
                    (kind, std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui").join(name)).unwrap_or_default())
                }
            };
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {kind}; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(&body);
        });
    }
}

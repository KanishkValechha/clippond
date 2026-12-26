//! For tests only: sits between devices and makes their network misbehave.
//!
//! It reads one command per line and answers each with one line.
//!
//! ```text
//! open <route> <address>   listens on a loopback port that leads there, and
//!                          answers with it. Ports on one route share its fate
//! delay <route> <ms>       each way
//! rate <route> <bits per second, or 0 for no limit>
//! mode <route> open|frozen|dropping|down
//! cut <route>              closes every connection. New ones may be made
//! ```

use clippond_core::testing::{Mode, Shaper};
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};
use tokio::net::{TcpListener, TcpStream};

fn main() -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let mut routes: HashMap<String, Arc<Shaper>> = HashMap::new();
    // Ends with whoever started it.
    for line in std::io::stdin().lines() {
        match runtime.block_on(obey(&line?, &mut routes)) {
            Ok(answer) => println!("ok {answer}"),
            Err(why) => println!("error {why}"),
        }
    }
    Ok(())
}

async fn obey(line: &str, routes: &mut HashMap<String, Arc<Shaper>>) -> Result<String, String> {
    let words: Vec<_> = line.split_whitespace().collect();
    let (&[command, name], rest) = words.split_first_chunk().ok_or("what about which route?")?;
    let route = routes
        .entry(name.to_string())
        .or_insert_with(Shaper::new)
        .clone();
    let value = rest.first().copied();
    let number = || {
        value
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or("not a number")
    };
    match command {
        "open" => {
            let to: SocketAddr = value.and_then(|v| v.parse().ok()).ok_or("not an address")?;
            if !to.ip().is_loopback() {
                return Err("only this computer can be reached".into());
            }
            return open(route, to)
                .await
                .map(|p| p.to_string())
                .map_err(|e| e.to_string());
        }
        "delay" => route.set_delay(Duration::from_millis(number()?)),
        "rate" => route.set_rate(Some(number()?).filter(|r| *r > 0)),
        "mode" => route.set_mode(match value {
            Some("open") => Mode::Open,
            Some("frozen") => Mode::Frozen,
            Some("dropping") => Mode::Dropping,
            Some("down") => Mode::Down,
            _ => return Err("not a mode".into()),
        }),
        "cut" => route.cut(),
        _ => return Err("not a command".into()),
    }
    Ok(String::new())
}

async fn open(route: Arc<Shaper>, to: SocketAddr) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        while let Ok((here, _)) = listener.accept().await {
            let route = route.clone();
            tokio::spawn(async move {
                // Taking the call and then saying nothing is what silence looks
                // like from outside. A route that is down hangs up instead.
                let Ok(there) = TcpStream::connect(to).await else {
                    return;
                };
                if here.set_nodelay(true).and(there.set_nodelay(true)).is_ok() {
                    route.join(here, there).await;
                }
            });
        }
    });
    Ok(port)
}

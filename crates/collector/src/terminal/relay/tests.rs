use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::handshake::server::{Request, Response},
};

use super::*;
use crate::terminal::{Viewer, machine::tests::machine};

const ID: &str = "ffffffff0006";

/// A browser as the machine meets it: the far end of the socket it dials.
struct Browser(WebSocketStream<TcpStream>);

impl Browser {
    async fn send(&mut self, control: &Control) {
        self.0.send(frame(control)).await.unwrap();
    }

    async fn keys(&mut self, keys: &str) {
        let keys = Message::Binary(keys.as_bytes().to_vec().into());
        self.0.send(keys).await.unwrap();
    }

    /// Reads on until `found` in the control messages, or in what was drawn.
    async fn until<T>(&mut self, mut found: impl FnMut(Result<&Control, &str>) -> Option<T>) -> T {
        let mut drawn = Vec::new();
        let read = async {
            loop {
                let hit = match self.0.next().await.expect("the socket stays").unwrap() {
                    Message::Text(text) => found(Ok(&serde_json::from_str(&text).unwrap())),
                    Message::Binary(bytes) => {
                        drawn.extend(bytes);
                        found(Err(&String::from_utf8_lossy(&drawn)))
                    }
                    _ => None,
                };
                if let Some(hit) = hit {
                    return hit;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), read)
            .await
            .expect("it comes")
    }

    async fn drawn(&mut self, needle: &str) {
        self.until(|got| got.is_err_and(|text| text.contains(needle)).then_some(()))
            .await;
    }

    /// The next size it is told.
    async fn sized(&mut self) -> (u16, u16, bool) {
        self.until(|got| match got {
            Ok(Control::Size { cols, rows, yours }) => Some((*cols, *rows, *yours)),
            _ => None,
        })
        .await
    }

    /// Who is on the shell, as it is told next; `*` after who sizes it.
    async fn told(&mut self) -> Vec<String> {
        let name = |v: &Viewer| {
            let you = if v.you { "me" } else { v.name.as_str() };
            format!("{you}{}", if v.sizes { "*" } else { "" })
        };
        self.until(|got| match got {
            Ok(Control::Viewers { viewers }) => Some(viewers.iter().map(name).collect()),
            _ => None,
        })
        .await
    }
}

/// Has `machine` put a browser on the shell; the socket it dials, and what
/// it said first.
async fn browse(
    machine: &Arc<Machine>,
    hub: &TcpListener,
    name: &str,
    opening: Opening,
    size: (u16, u16),
    take: bool,
) -> (Browser, Control) {
    let asked = Asked {
        opening,
        size,
        take,
        seat: Seat {
            key: format!("seat-{name}"),
            name: name.to_owned(),
        },
    };
    let machine = machine.clone();
    tokio::spawn(async move { run(&machine, ID, asked).await.unwrap() });
    let (stream, _) = tokio::time::timeout(Duration::from_secs(10), hub.accept())
        .await
        .expect("the machine dials")
        .unwrap();
    let wanted = format!("/collect/terminal/{ID}?seat=seat-{name}");
    #[allow(clippy::result_large_err, reason = "the library's type")]
    let met = |request: &Request, response: Response| {
        assert_eq!(request.uri().to_string(), wanted);
        Ok(response)
    };
    let mut browser = Browser(accept_hdr_async(stream, met).await.unwrap());
    let ready = browser.until(|got| got.ok().cloned()).await;
    (browser, ready)
}

fn ready(cols: u16, rows: u16, fresh: bool, yours: bool) -> Control {
    let id = ID.to_owned();
    Control::Ready {
        id,
        cols,
        rows,
        fresh,
        yours,
    }
}

#[test]
fn the_machine_meets_each_browser_by_its_seat() {
    let seat = |key: &str| Seat {
        key: key.into(),
        name: "desk".into(),
    };
    assert_eq!(meeting("abc", &seat("n1")), "/terminal/abc?seat=n1");
    assert_eq!(meeting("abc", &seat("")), "/terminal/abc");
}

#[tokio::test]
async fn several_browsers_share_a_shell_that_has_the_size_of_the_one_it_is_used_from() {
    let hub = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/collect", hub.local_addr().unwrap());
    let (_server, machine) = machine("share", &url);

    let new = Opening::New {
        cwd: "/tmp".into(),
        title: None,
        session: None,
        timeout_mins: Some(90),
    };
    let (mut desk, said) = browse(&machine, &hub, "desk", new, (120, 40), true).await;
    assert_eq!(said, ready(120, 40, true, true));
    assert_eq!(desk.told().await, ["me*"]);
    assert_eq!(machine.tmux.list().await[0].shell.timeout_mins, Some(90));
    desk.keys("echo one-$((1+0))\n").await;
    desk.drawn("one-1").await;

    // a phone that only got its connection back: nothing changes for the desk
    let kept = || Opening::Kept;
    let (mut phone, said) = browse(&machine, &hub, "phone", kept(), (45, 30), false).await;
    assert_eq!(said, ready(120, 40, false, false));
    phone.drawn("one-1").await;
    assert_eq!(phone.told().await, ["desk*", "me"]);
    assert_eq!(desk.told().await, ["me*", "phone"]);

    // its screen turns: noted, for when it is used
    phone.send(&Control::Resize { cols: 80, rows: 20 }).await;
    phone.keys("echo two-$((1+1))\n").await;
    desk.drawn("two-2").await;
    phone.drawn("two-2").await;

    // the keyboard comes to it: the shell is the phone's size, the desk follows
    phone.send(&Control::Take { cols: 80, rows: 20 }).await;
    assert_eq!(desk.told().await, ["phone*", "me"]);
    assert_eq!(desk.sized().await, (120, 40, false));
    assert_eq!(desk.sized().await, (80, 20, false));
    assert!(phone.sized().await.2);
    // and the desk's own screen is its own affair now
    desk.send(&Control::Resize {
        cols: 200,
        rows: 50,
    })
    .await;

    // the phone goes: the desk has it back, and is told to fit it again
    drop(phone);
    assert_eq!(desk.told().await, ["me*"]);
    assert_eq!(desk.sized().await, (80, 20, true));
    desk.send(&Control::Resize {
        cols: 200,
        rows: 50,
    })
    .await;
    assert_eq!(desk.sized().await, (200, 50, true));

    // ended from the panel: whoever is on it hears why
    let (mut tablet, _) = browse(&machine, &hub, "tablet", kept(), (60, 20), false).await;
    machine.ask("a-1".into(), ID.into(), crate::terminal::TerminalAsk::Kill);
    for browser in [&mut desk, &mut tablet] {
        let why = browser
            .until(|got| match got {
                Ok(Control::Closed { reason, .. }) => Some(*reason),
                _ => None,
            })
            .await;
        assert_eq!(why, Ended::Killed);
    }
}

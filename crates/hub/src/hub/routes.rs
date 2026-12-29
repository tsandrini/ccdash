//! The API's routes with the permission each needs. [`Routes`] is the
//! only way a route gets under `/api/v1`: it takes the code with the
//! handler, checks it before the handler runs (403 with what is missing,
//! logged with the token's id and label) and keeps the table the tests go
//! through, so no route is without its code and none is left unchecked.
//! `super::http::routes` lists them all.

use axum::{
    Router,
    extract::Request,
    handler::Handler,
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{self, MethodRouter},
};
use tracing::info;

use super::http::{App, Caller};
use crate::permissions::Permission;

/// One route of the API and what a token needs to call it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Route {
    pub method: Method,
    /// Under `/api/v1`, as registered (`/sessions/{id}`).
    pub path: &'static str,
    /// None: any live token may (only what the caller itself is, and
    /// ending its own token: `/me`).
    pub needs: Option<Permission>,
}

/// The API's router in the making, and the table of what went into it.
pub(crate) struct Routes<S = App> {
    router: Router<S>,
    table: Vec<Route>,
}

impl<S: Clone + Send + Sync + 'static> Routes<S> {
    pub fn new() -> Self {
        Self {
            router: Router::new(),
            table: Vec::new(),
        }
    }

    fn add(
        mut self,
        method: Method,
        path: &'static str,
        needs: Option<Permission>,
        route: MethodRouter<S>,
    ) -> Self {
        let route = match needs {
            Some(needs) => guard(route, needs),
            None => route,
        };
        self.router = self.router.route(path, route);
        self.table.push(Route {
            method,
            path,
            needs,
        });
        self
    }

    /// `GET path` for a token that holds `needs`.
    pub fn get<H, T>(self, path: &'static str, needs: Permission, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        self.add(Method::GET, path, Some(needs), routing::get(handler))
    }

    /// `POST path` for a token that holds `needs`.
    pub fn post<H, T>(self, path: &'static str, needs: Permission, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        self.add(Method::POST, path, Some(needs), routing::post(handler))
    }

    /// `PUT path` for a token that holds `needs`.
    pub fn put<H, T>(self, path: &'static str, needs: Permission, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        self.add(Method::PUT, path, Some(needs), routing::put(handler))
    }

    /// `PATCH path` for a token that holds `needs`.
    pub fn patch<H, T>(self, path: &'static str, needs: Permission, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        self.add(Method::PATCH, path, Some(needs), routing::patch(handler))
    }

    /// `DELETE path` for a token that holds `needs`.
    pub fn delete<H, T>(self, path: &'static str, needs: Permission, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        self.add(Method::DELETE, path, Some(needs), routing::delete(handler))
    }

    /// `GET path` for any live token: what the caller itself is. Nothing
    /// else belongs here.
    pub fn get_for_any_token<H, T>(self, path: &'static str, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        self.add(Method::GET, path, None, routing::get(handler))
    }

    /// `DELETE path` for any live token: the caller ending its own token.
    /// Nothing else belongs here.
    pub fn delete_for_any_token<H, T>(self, path: &'static str, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        self.add(Method::DELETE, path, None, routing::delete(handler))
    }

    /// Takes in the routes another module declares.
    pub fn merge(mut self, other: Self) -> Self {
        self.router = self.router.merge(other.router);
        self.table.extend(other.table);
        self
    }

    /// The router, to go behind the token check, and the table of what is
    /// in it.
    pub fn finish(self) -> (Router<S>, Vec<Route>) {
        (self.router, self.table)
    }
}

/// `route` behind the check for `needs`; the check runs for the route's
/// own method only, before its handler.
fn guard<S: Clone + Send + Sync + 'static>(
    route: MethodRouter<S>,
    needs: Permission,
) -> MethodRouter<S> {
    route.route_layer(middleware::from_fn(move |request: Request, next: Next| {
        require(needs, request, next)
    }))
}

async fn require(needs: Permission, request: Request, next: Next) -> Response {
    match request.extensions().get::<Caller>() {
        Some(caller) if caller.holds(needs) => next.run(request).await,
        Some(caller) => {
            info!(
                "api: {} refused {} {}: missing {needs}",
                caller.named(),
                request.method(),
                request.uri().path()
            );
            caller.denied("do that", vec![needs]).into_response()
        }
        // NOTE: the token check puts the caller on every request: without one, nothing goes
        None => StatusCode::UNAUTHORIZED.into_response(),
    }
}

/// Keeps every signal away from the thread it is made on, until dropped.
///
/// A signal with a handler (the `SIGCHLD` of a child another test
/// started) ends a read on a socket that has a timeout with `EINTR`,
/// whatever the handler's flags (signal(7)). For [`call`] that is the wait
/// for the answer, after the request was sent: asking again would run it
/// twice, so the wait is kept from being interrupted instead.
#[cfg(all(test, unix))]
struct Unsignalled(libc::sigset_t);

#[cfg(all(test, unix))]
impl Unsignalled {
    fn new() -> Self {
        // SAFETY: both sets are this frame's own, and only this thread's mask changes
        unsafe {
            let mut all: libc::sigset_t = std::mem::zeroed();
            let mut before: libc::sigset_t = std::mem::zeroed();
            libc::sigfillset(&mut all);
            libc::pthread_sigmask(libc::SIG_BLOCK, &all, &mut before);
            Self(before)
        }
    }
}

#[cfg(all(test, unix))]
impl Drop for Unsignalled {
    fn drop(&mut self) {
        // SAFETY: the mask this thread had before, read by the call that changed it
        unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut()) };
    }
}

/// One request to a test's server: the status and the body as JSON (null
/// when it is none). Only the head of the answer is waited for, so a
/// stream that never ends answers too.
#[cfg(test)]
pub(crate) async fn call(
    addr: std::net::SocketAddr,
    method: &Method,
    path: &str,
    bearer: Option<&str>,
    body: Option<serde_json::Value>,
) -> (u16, serde_json::Value) {
    let (status, text) = fetch(addr, method, path, bearer, body, true).await;
    (status, serde_json::from_str(&text).unwrap_or_default())
}

/// One request to a test's server: the status and the body as text,
/// whatever its kind (bytes that are no text read lossy), up to 4 MiB.
/// Not for a stream that never ends.
#[cfg(test)]
pub(crate) async fn read(
    addr: std::net::SocketAddr,
    method: &Method,
    path: &str,
    bearer: Option<&str>,
    body: Option<serde_json::Value>,
) -> (u16, String) {
    fetch(addr, method, path, bearer, body, false).await
}

/// The request behind [`call`] and [`read`]: with `json_only`, a body of
/// another kind is not read.
#[cfg(test)]
async fn fetch(
    addr: std::net::SocketAddr,
    method: &Method,
    path: &str,
    bearer: Option<&str>,
    body: Option<serde_json::Value>,
    json_only: bool,
) -> (u16, String) {
    use std::io::Read;

    let (method, url) = (method.clone(), format!("http://{addr}{path}"));
    let bearer = bearer.map(str::to_owned);
    tokio::task::spawn_blocking(move || {
        // NOTE: the pool's threads are used again: the mask is put back when this ends
        #[cfg(unix)]
        let _quiet = Unsignalled::new();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .into();
        let empty = matches!(method, Method::POST | Method::PUT | Method::PATCH);
        let mut request = axum::http::Request::builder().method(method).uri(url);
        if let Some(bearer) = bearer {
            request = request.header("Authorization", format!("Bearer {bearer}"));
        }
        // NOTE: nothing goes out behind the head unasked: a hub that refuses on the head has
        // closed by then, and Windows drops an answer whose connection is reset
        let response = match body {
            Some(body) => agent.run(
                request
                    .header("Content-Type", "application/json")
                    .header("Expect", "100-continue")
                    .body(body.to_string())
                    .unwrap(),
            ),
            None if empty => agent.run(request.header("Content-Length", "0").body(()).unwrap()),
            None => agent.run(request.body(()).unwrap()),
        }
        .unwrap();
        let status = response.status().as_u16();
        let json = response
            .headers()
            .get("content-type")
            .is_some_and(|v| v.as_bytes().starts_with(b"application/json"));
        let mut bytes = Vec::new();
        if json || !json_only {
            let _ = response
                .into_body()
                .into_reader()
                .take(4 << 20)
                .read_to_end(&mut bytes);
        }
        (status, String::from_utf8_lossy(&bytes).into_owned())
    })
    .await
    .unwrap()
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use axum::Extension;
    use tokio::net::TcpListener;

    use super::*;
    use crate::permissions::{Grant, Preset};

    /// Serves `routes`, every request made by a token of `grant` (none:
    /// the token check did not run).
    async fn served(routes: Routes<()>, grant: Option<Grant>) -> std::net::SocketAddr {
        let (router, _) = routes.finish();
        let router = match grant {
            Some(grant) => router.layer(Extension(Caller::new(None, grant))),
            None => router,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        addr
    }

    async fn status(addr: std::net::SocketAddr, method: Method, path: &str) -> u16 {
        call(addr, &method, path, None, None).await.0
    }

    #[tokio::test]
    async fn a_route_is_refused_before_its_handler_runs() {
        let reached = Arc::new(AtomicUsize::new(0));
        let handler = |reached: &Arc<AtomicUsize>| {
            let reached = reached.clone();
            move || {
                let reached = reached.clone();
                async move {
                    reached.fetch_add(1, Ordering::SeqCst);
                    "done"
                }
            }
        };
        let routes = || {
            Routes::<()>::new()
                .get("/thing", Permission::SessionsRead, handler(&reached))
                .post("/thing", Permission::SessionsStop, handler(&reached))
                .delete("/thing/{id}", Permission::DevicesManage, handler(&reached))
                .get_for_any_token("/me", handler(&reached))
        };
        let (_, table) = routes().finish();
        assert_eq!(
            table
                .iter()
                .map(|r| (r.method.as_str(), r.path, r.needs))
                .collect::<Vec<_>>(),
            [
                ("GET", "/thing", Some(Permission::SessionsRead)),
                ("POST", "/thing", Some(Permission::SessionsStop)),
                ("DELETE", "/thing/{id}", Some(Permission::DevicesManage)),
                ("GET", "/me", None),
            ]
        );

        let reader = served(routes(), Some(Grant::Preset(Preset::ReadOnly))).await;
        assert_eq!(status(reader, Method::GET, "/thing").await, 200);
        assert_eq!(status(reader, Method::GET, "/me").await, 200);
        assert_eq!(reached.load(Ordering::SeqCst), 2);
        let refused = call(reader, &Method::POST, "/thing", None, None).await;
        assert_eq!(
            refused,
            (
                403,
                serde_json::json!({
                    "message": "the hub's token may not do that: missing sessions:stop",
                    "required": ["sessions:stop"],
                    "missing": ["sessions:stop"],
                })
            )
        );
        assert_eq!(status(reader, Method::DELETE, "/thing/7").await, 403);
        // neither refusal reached a handler
        assert_eq!(reached.load(Ordering::SeqCst), 2);
        // a method the path does not have is no question of permissions
        assert_eq!(status(reader, Method::PUT, "/thing").await, 405);

        let owner = served(routes(), Some(Grant::OWNER)).await;
        for (method, path) in [
            (Method::GET, "/thing"),
            (Method::POST, "/thing"),
            (Method::DELETE, "/thing/7"),
            (Method::GET, "/me"),
        ] {
            assert_eq!(status(owner, method, path).await, 200);
        }
        assert_eq!(reached.load(Ordering::SeqCst), 6);

        // a set of its own passes exactly what it names
        let stopper = served(routes(), Some(Grant::of([Permission::SessionsStop]))).await;
        assert_eq!(status(stopper, Method::POST, "/thing").await, 200);
        assert_eq!(status(stopper, Method::GET, "/thing").await, 403);
        assert_eq!(reached.load(Ordering::SeqCst), 7);
    }

    #[tokio::test]
    async fn without_the_token_check_nothing_goes() {
        let routes =
            Routes::<()>::new().get("/thing", Permission::SessionsRead, || async { "done" });
        let addr = served(routes, None).await;
        assert_eq!(status(addr, Method::GET, "/thing").await, 401);
    }
}

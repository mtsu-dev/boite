//! The doors that only an agent of this machine goes through, with the token its process was given.

use super::{Body, Server, bearer, reply, who::elsewhere};
use crate::{Caller, gateway, mcp, token};
use hyper::{Request, Response, StatusCode, body::Incoming};
use serde_json::json;
use std::net::IpAddr;

impl Server {
    /// An agent of this machine asks for its model.
    pub(super) async fn dsh(&self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let near = elsewhere(request.headers(), from).is_none();
        let holder = |token: &str| match self.holder(token).ok()?? {
            Caller::Agent(thread) if near => Some(thread),
            _ => None,
        };
        gateway::dsh::answer(self.app, request, holder).await
    }

    /// An agent of this machine speaks to its MCP servers.
    pub(super) async fn mcp(&self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let near = elsewhere(request.headers(), from).is_none();
        let token = bearer(request.headers()).filter(|_| near).map(token::hash);
        match token.and_then(|token| self.holder(&token).ok()?) {
            Some(Caller::Agent(thread)) => mcp::door::answer(self.app, thread, request).await,
            _ => reply(StatusCode::UNAUTHORIZED, &json!({ "error": "Only an agent of this machine is let in." })),
        }
    }
}

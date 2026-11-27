//! Gamegit HTTP server.

pub mod api;
pub mod auth;
pub mod config;
pub mod error;
pub mod git_http;
pub mod slug;
pub mod state;

use axum::Router;
use state::AppState;

pub fn router(state: AppState) -> Router {
    Router::new().merge(api::routes()).merge(git_http::routes()).with_state(state)
}

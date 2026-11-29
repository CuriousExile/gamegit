//! Gamegit HTTP server.

pub mod api;
pub mod auth;
pub mod code;
pub mod config;
pub mod error;
pub mod game;
pub mod git_http;
pub mod mr;
pub mod score_cli;
pub mod slug;
pub mod state;
#[cfg(test)]
pub(crate) mod testutil;
pub mod textdiff;
pub mod web;

use axum::Router;
use state::AppState;

pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(api::routes())
        .merge(git_http::routes())
        .fallback(web::serve)
        .with_state(state)
}

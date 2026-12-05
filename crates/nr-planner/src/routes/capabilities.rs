//! `GET /v1/capabilities`: what can be requested right now.

use axum::Json;
use axum::extract::State;
use nr_shared::api::CapabilitiesView;

use crate::app::AppState;
use crate::services::requests::capabilities::describe;

pub(super) async fn get(State(state): State<AppState>) -> Json<CapabilitiesView> {
    Json(describe(&state.directory.snapshot(), &state.cfg.limits))
}

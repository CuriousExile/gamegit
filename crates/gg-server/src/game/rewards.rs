//! Who is rewarded when a merge request merges.

use gg_store::MergeRequest;

use crate::{error::ApiError, state::AppState};

/// Users whose approval counts at the merge request's current head (R5), excluding the
/// author, sorted.
pub async fn reviewers(st: &AppState, mr: &MergeRequest) -> Result<Vec<i64>, ApiError> {
    Ok(crate::mr::valid_approvers(
        mr,
        &st.store.approvals(mr.id).await?,
    ))
}

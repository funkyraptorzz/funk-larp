//! The lit windows of buildings far away wait for the work that picks them.
//!
//! In the engine's picture every window far away is lit, and bright. Then some twenty dispatches of one program find out which of them are to be seen and
//! write a list and the numbers of an indirect draw, and draws by those numbers give each of these windows the light it should have, most of them little.
//! The engine puts no barrier between the two. A card that has not finished the dispatches when it reads the numbers draws nothing, or not all: whole
//! towers have every window lit white, for as long as that goes on or for one frame, and they flicker.
//!
//! So there is a barrier in front of these draws. It names what comes behind it, the numbers of an indirect draw above all: in VODKA a barrier for
//! anything by anybody right behind each of the dispatches did not end it on an RX 9070 XT, and this one did (its issue 3340: every window white in 160 of 161
//! frames without it, in none of 1,158 with it, by the same program at the same place, as fast as before). NVIDIA's cards seem to wait at the change from
//! dispatches to draws by themselves, so there it may change nothing. It is Obuk0's, tried and written for VODKA by BUZZARDGTA (its pull request 4360).
//!
//! `LARP_WINDOW_FENCE=0` leaves it out, to compare.
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;

const SWITCH: &str = "LARP_WINDOW_FENCE";

/// The program for pixels that gives the windows their light (PS_DistantWindowEmissivesDeferred). Two for corners go with it, and nothing else does.
pub(super) const LIGHTS: u64 = 0xa09d_cf11_2c93_45a7;
/// The program that picks them (CS_DistanceWindowEmissivesCulling).
pub(super) const PICKS: u64 = super::night::CULL;

/// Whether nobody has switched it off.
pub(super) fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| {
        let wanted = asked(std::env::var(SWITCH).ok().as_deref());
        if !wanted {
            tracing::info!("PC renderer: the lit windows far away do not wait for the work that picks them ({SWITCH}=0)");
        }
        wanted
    })
}

fn asked(said: Option<&str>) -> bool {
    said.is_none_or(|v| v.trim() != "0")
}

/// What was picked is there for the draws that come.
const PICKED: D3D12_GLOBAL_BARRIER = D3D12_GLOBAL_BARRIER {
    SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
    SyncAfter: D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 | D3D12_BARRIER_SYNC_ALL_SHADING.0),
    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
    AccessAfter: D3D12_BARRIER_ACCESS(D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0),
};

/// Has the list wait for the dispatches in front of it.
pub(super) fn wait(list: &ID3D12GraphicsCommandList7) {
    let group = [D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &PICKED } }];
    // SAFETY: an open list; a barrier that lives for the call.
    unsafe { list.Barrier(&group) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_there_unless_somebody_says_no() {
        assert!(asked(None) && asked(Some("")) && asked(Some("1")));
        assert!(!asked(Some("0")) && !asked(Some(" 0 ")));
    }
}

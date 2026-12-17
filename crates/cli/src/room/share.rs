//! `dbml run --share`: abre a sala do terminal (com relay externo e segredo opcionais).

use crate::args::ShareArgs;
use crate::room::{HostRoomInfo, HostRoomOptions, RoomOrigin, relay_client};
use crate::state::AppState;

/// Abre a sala do `--share` para o documento ativo e, com `--relay`, a registra no relay
/// (usando `--relay-secret`). A sala fica marcada como [`RoomOrigin::Share`].
///
/// # Errors
///
/// Falha ao abrir a sala local ou ao registrá-la no relay (a sala local é desfeita).
pub async fn start_shared_room(
    state: &AppState,
    base_origin: &str,
    share: &ShareArgs,
) -> Result<HostRoomInfo, String> {
    let (dbml, layout_snap, dbml_path, layout_path) = {
        let doc = state.doc.read().await;
        let snap = doc
            .layout
            .as_deref()
            .and_then(|raw| collab::SidecarLayoutSnapshot::from_json_str(raw).ok())
            .unwrap_or_default();
        (
            doc.content.clone(),
            snap,
            doc.file_path.clone(),
            doc.layout_path.clone(),
        )
    };
    let options = HostRoomOptions {
        relay: share.relay.clone(),
        p2p: share.p2p,
        stun_servers: share.resolved_stun_servers(),
        host_display_name: share.room_name.clone(),
        origin: RoomOrigin::Share,
    };
    let info = state
        .rooms
        .start_host_room_with_options(
            base_origin,
            &dbml,
            &layout_snap,
            dbml_path,
            layout_path,
            options,
        )
        .map_err(|err| err.to_string())?;
    relay_client::register_host_room(&state.rooms, &info, share.relay_secret.clone()).await?;
    Ok(info)
}

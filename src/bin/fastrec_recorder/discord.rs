//! Keeps the Discord status up to date.

use fastrec::discord_rpc::Activity;

use super::*;

/// Sent again even when nothing changed: writing to a pipe whose Discord was
/// restarted is how we notice and connect anew.
const SEND_AGAIN: Duration = Duration::from_secs(15);

pub(super) fn run_discord_rpc_loop(core: &Arc<Mutex<DaemonCore>>, stop: &AtomicBool) {
    let mut discord = DiscordRpcClient::default();
    let mut source: Option<String> = None;
    let mut since = unix_now_secs();
    let mut shown: Option<(String, Activity, Instant)> = None;

    while !stop.load(Ordering::Acquire) {
        let wanted = core.lock().ok().map(|g| {
            let own_id = g.config.app.discord_id.trim();
            let app_id = if own_id.is_empty() { fastrec::config::DEFAULT_DISCORD_APP_ID } else { own_id };
            let now = g.source_name().map(str::to_owned);
            // Without a program of its own at Discord there is no status.
            (g.config.app.discord && !app_id.is_empty(), app_id.to_owned(), now, g.config.replay.on)
        });
        let on = matches!(wanted, Some((true, ..)));
        if let Some((true, app_id, now, replay_on)) = wanted {
            if now != source {
                (source, since) = (now, unix_now_secs());
            }
            let activity = Activity::of(source.as_deref(), replay_on, since);
            let up_to_date = discord.is_connected_to(&app_id)
                && shown.as_ref().is_some_and(|(id, a, at)| *id == app_id && *a == activity && at.elapsed() < SEND_AGAIN);
            if !up_to_date {
                let worked = discord.show(&app_id, &activity);
                shown = worked.then(|| (app_id, activity, Instant::now()));
            }
        } else if shown.take().is_some() {
            discord.clear();
        }
        // A source or setting change wakes us immediately. Otherwise only
        // reconnect or refresh the status, and sleep indefinitely while off.
        let timeout = on.then(|| shown.as_ref().map_or(Duration::from_secs(6),
            |(_, _, at)| SEND_AGAIN.saturating_sub(at.elapsed())));
        STATUS_CHANGE.wait(timeout);
    }
    discord.clear();
}

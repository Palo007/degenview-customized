# Getting alerts on Windows

1. In DegenView, Settings ▸ Notifications: turn on Price Alert Delivery, Sound, In-App Banners and
   Windows Notifications. "Open" there takes you to the Windows page below.
2. The alert must be Active (Alerts pane). An alert set to fire Once turns Triggered after it fires;
   choose "Every time" to keep it watching. Paused alerts never fire.
3. DegenView must be running: on Windows there is no background agent, so alerts are watched only
   while the app is open (it can sit minimised; the DegenView icon in the notification area shows it
   is watching).
4. Windows 10: Settings ▸ System ▸ Notifications & actions: "Get notifications from apps and other
   senders" on; under the senders list DegenView on (it appears after its first notification), with
   "Show notification banners" and "Play a sound" on. Focus assist (System ▸ Focus assist): Off, or
   Priority only with DegenView added; also check its automatic rules ("When I'm playing a game",
   "When I'm using an app in full screen mode").
5. Windows 11: Settings ▸ System ▸ Notifications: Notifications on, DegenView on with banners and
   sound; Do not disturb off, or DegenView added under "Set priority notifications"; check the
   automatic Do not disturb rules (full screen, games, duplicating the display).
6. Sound: DegenView plays the Windows "Exclamation" sound (Control Panel ▸ Sound ▸ Sounds ▸ Program
   Events). If that event is set to (None) or the system volume is muted you hear nothing.
7. Trend-line alerts: the alert follows the line as drawn. A line that ends in the past keeps being
   watched only when "Keep following the line past its end" is on in the alert (on by default for new
   alerts); extending the line to the right in its style does the same.
8. The market needs live prices: alerts are checked each second while quotes arrive. If a data
   source is failing, the alert waits; the Alerts pane shows the alert's status.
9. Clicking the banner or the Windows notification opens the alert's chart with the alert in view.

## Clicking a notification opens the chart

Clicking the banner text in the app, or the Windows notification itself, opens the alert's chart, the same as a row in the Alerts pane. The price alert's notification carries its `alertID`; the Windows notifier keeps the id of the balloon shown last, pushes it when the balloon is clicked (`NIN_BALLOONUSERCLICK`) and `Notifier::take_clicked` hands the ids to `tick_alerts`, which queues `AppAction::OpenAlert`. The app opens the chart in the focused chart tab, else the newest one, else a new tab. Script alerts carry no alert id and open nothing. Windows reports the click only for the balloon on screen: one clicked from Action Center after a newer balloon replaced it opens the newer alert.

## For developers

The notification-area icon lives in `src/service/alert/windows_notifications.rs` (thread `degenview-notify`, `Shell_NotifyIconW`, no sound: the app plays its own). `default_notifier()` returns it on Windows unless `DEGENVIEW_NO_NOTIFICATIONS` or `DEGENVIEW_NO_KEYCHAIN` is set. Check once with `cargo test --locked --lib posts_one_balloon -- --ignored`.

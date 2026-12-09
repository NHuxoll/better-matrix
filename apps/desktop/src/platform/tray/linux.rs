//! What Rune's StatusNotifier tray doesn't check: that a host can actually show the icon, and
//! that the watcher lists this process's item. Rune trusts the watcher's
//! `IsStatusNotifierHostRegistered`, which stays true where nothing shows the icon: Plasma's
//! host outlives the panel's tray widget, and KDE's watcher in KDED reports a host with no panel
//! tray at all.

use std::future::Future;
use std::time::Duration;

use futures_lite::future::{block_on, race};
use zbus::names::{BusName, OwnedBusName};
use zbus::{Connection, Proxy, fdo::DBusProxy, proxy};

use super::Seen;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const PLASMA_SHELL: &str = "org.kde.plasmashell";
const PLASMA_HAS_TRAY: &str = r#"print(panels().concat(desktops()).some(function (container) {
    return container.screen >= 0 && container.widgets("org.kde.plasma.systemtray").length > 0;
}));"#;
const RPC_TIMEOUT: Duration = Duration::from_secs(1);

/// The session bus, asked on the tray's watcher thread.
pub struct Host {
    connection: Connection,
}

impl Host {
    /// Connects to the session bus; none without one (Rune's tray then has none either).
    pub fn connect() -> Option<Self> {
        let connection = block_on(timed(RPC_TIMEOUT, Connection::session()))?.ok()?;
        Some(Self { connection })
    }

    /// Whether a host shows this process's icon.
    pub fn check(&mut self) -> Seen {
        let checked = block_on(timed(RPC_TIMEOUT, async {
            let watcher = host_watcher(&self.connection).await?;
            let bus = DBusProxy::new(&self.connection).await?;
            availability(&watcher, &bus).await
        }));
        match checked {
            Some(Ok(seen)) => seen,
            Some(Err(_)) | None => Seen::Unsure,
        }
    }
}

async fn availability(watcher: &Proxy<'_>, bus: &DBusProxy<'_>) -> zbus::Result<Seen> {
    if !watcher.get_property::<bool>("IsStatusNotifierHostRegistered").await? {
        return Ok(Seen::Absent);
    }
    let names = bus.list_names().await?;
    if !host_available(watcher.connection(), bus, &names).await? {
        return Ok(Seen::Absent);
    }
    let registered: Vec<String> = watcher.get_property("RegisteredStatusNotifierItems").await?;
    // Watchers list the item's bus name (Rune's tray registers its connection's unique name),
    // optionally followed by an object path.
    let me = std::process::id();
    for item in &registered {
        let Ok(name) = BusName::try_from(item.split('/').next().unwrap_or_default()) else { continue };
        if bus.get_connection_unix_process_id(name).await.is_ok_and(|pid| pid == me) {
            return Ok(Seen::Shown);
        }
    }
    Ok(Seen::Unsure)
}

async fn host_available(connection: &Connection, bus: &DBusProxy<'_>, names: &[OwnedBusName]) -> zbus::Result<bool> {
    let plasma = if names.iter().any(|name| name.as_str() == PLASMA_SHELL) {
        Some(bus.get_name_owner(PLASMA_SHELL.try_into()?).await?)
    } else {
        None
    };
    let mut plasma_host = false;
    for host in names.iter().filter(|name| {
        name.starts_with("org.kde.StatusNotifierHost-") || name.starts_with("org.freedesktop.StatusNotifierHost-")
    }) {
        if let Some(plasma) = &plasma
            && bus.get_name_owner(host.clone().into_inner()).await? == *plasma
        {
            plasma_host = true;
        } else {
            return Ok(true);
        }
    }
    if plasma_host {
        // Plasma's singleton can keep its host name after the last tray widget is removed.
        // Ask the shell for the presence of a widget on a screen. The query only reads it.
        let shell = Proxy::new(connection, PLASMA_SHELL, "/PlasmaShell", "org.kde.PlasmaShell").await?;
        let result: String = shell.call("evaluateScript", &(PLASMA_HAS_TRAY,)).await?;
        return Ok(result.trim() == "true");
    }
    // Plasma's watcher in KDED reports true even when the panel's tray is gone.
    // Check who owns the watcher so hosts built into a watcher, such as GNOME's, still work.
    for kded in names.iter().filter(|name| matches!(name.as_str(), "org.kde.kded6" | "org.kde.kded5")) {
        if bus.get_name_owner(kded.clone().into_inner()).await? == bus.get_name_owner(WATCHER.try_into()?).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn host_watcher(connection: &Connection) -> zbus::Result<Proxy<'_>> {
    proxy::Builder::new(connection)
        .destination(WATCHER)
        .path("/StatusNotifierWatcher")
        .interface(WATCHER)
        .cache_properties(proxy::CacheProperties::No)
        .build()
        .await
}

async fn timed<T>(timeout: Duration, operation: impl Future<Output = T>) -> Option<T> {
    race(async { Some(operation.await) }, async {
        async_io::Timer::after(timeout).await;
        None
    })
    .await
}

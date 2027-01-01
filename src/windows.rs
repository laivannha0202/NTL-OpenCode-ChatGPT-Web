//! Observe a previously identified browser window through X11 without looking at its tabs or page.
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, EventMask, PropMode, StackMode, Window,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

const MARKER: &str = "_NTL_WINDOW_GENERATION";

struct Display {
    c: RustConnection,
    root: Window,
}

impl Display {
    fn open() -> Option<Self> {
        let (c, screen) = x11rb::connect(None).ok()?;
        let root = c.setup().roots.get(screen)?.root;
        Some(Self { c, root })
    }

    fn atom(&self, name: &str) -> Option<u32> {
        Some(self.c.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom)
    }

    fn numbers(&self, window: Window, name: &str) -> Option<Vec<u32>> {
        let reply = self.c.get_property(false, window, self.atom(name)?, AtomEnum::ANY, 0, 4096).ok()?.reply().ok()?;
        (reply.bytes_after == 0).then_some(())?;
        Some(reply.value32()?.collect())
    }

    fn ours(&self, pid: u32) -> Option<Vec<Window>> {
        let all = self.numbers(self.root, "_NET_CLIENT_LIST")?;
        Some(all.into_iter().filter(|w| self.numbers(*w, "_NET_WM_PID").is_some_and(|ids| ids == [pid])).collect())
    }

    fn matches(&self, pid: i32, window: Window, marker: &str) -> Option<()> {
        let pid = u32::try_from(pid).ok()?;
        self.ours(pid)?.contains(&window).then_some(())?;
        let value = self.c.get_property(false, window, self.atom(MARKER)?, AtomEnum::STRING, 0, 8).ok()?.reply().ok()?;
        (value.bytes_after == 0 && value.value == marker.as_bytes()).then_some(())
    }

    fn ask(&self, window: Window, name: &str, data: [u32; 5]) -> Option<()> {
        let event = ClientMessageEvent::new(32, window, self.atom(name)?, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.c.send_event(false, self.root, mask, event).ok()?.check().ok()
    }
}

/// Whether the user's desktop is not on the screen, as behind the lock screen of LightDM, which runs on a terminal of its
/// own. There a browser loses the graphics card: one that runs quits, and a new one hangs without a window.
pub fn locked() -> bool {
    let file =
        std::env::var_os("NTL_TTY").filter(|_| cfg!(debug_assertions)).unwrap_or_else(|| "/sys/class/tty/tty0/active".into());
    let mine = std::env::var("XDG_VTNR").ok().filter(|n| !n.is_empty() && *n != "0");
    mine.is_some_and(|n| std::fs::read_to_string(file).is_ok_and(|shown| shown.trim() != format!("tty{n}")))
}

/// Windows of this browser process, or `None` when there is no X server to ask.
pub fn of(pid: i32) -> Option<Vec<u32>> {
    Display::open()?.ours(pid.try_into().ok()?)
}

/// Remember which X resource was seen, so reusing the same window ID cannot wake the replacement.
pub fn mark(pid: i32, window: u32, marker: &str) -> bool {
    let run = || {
        let d = Display::open()?;
        d.ours(pid.try_into().ok()?)?.as_slice().eq(&[window]).then_some(())?;
        d.c.change_property8(PropMode::REPLACE, window, d.atom(MARKER)?, AtomEnum::STRING, marker.as_bytes()).ok()?.check().ok()
    };
    run().is_some()
}

/// Whether the window is minimized. `None` when it is gone or nobody can tell.
pub fn hidden(pid: i32, window: u32, marker: &str) -> Option<bool> {
    let d = Display::open()?;
    d.matches(pid, window, marker)?;
    Some(d.numbers(window, "_NET_WM_STATE")?.contains(&d.atom("_NET_WM_STATE_HIDDEN")?))
}

/// Brings a minimized window back underneath everything else, and leaves the keyboard where it was.
pub fn wake(pid: i32, window: u32, marker: &str) -> bool {
    let run = || {
        let d = Display::open()?;
        d.matches(pid, window, marker)?;
        let active = d.numbers(d.root, "_NET_ACTIVE_WINDOW").and_then(|w| w.first().copied()).filter(|w| *w != 0 && *w != window);
        d.c.map_window(window).ok()?.check().ok()?;
        d.c.configure_window(window, &ConfigureWindowAux::new().stack_mode(StackMode::BELOW)).ok()?.check().ok()?;
        if let Some(active) = active {
            // 2: asked for by the user's own tool, so the window manager does not treat it as a page grabbing attention.
            d.ask(active, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0])?;
        }
        d.c.flush().ok()
    };
    run().is_some()
}

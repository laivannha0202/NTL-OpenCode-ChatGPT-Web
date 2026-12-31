//! The chat windows ntl opened, seen from outside through the X server: which exist, which are minimized, and closing
//! exactly one. Nothing here can see what is in a window. Without X11 every question is answered with "don't know".
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, EventMask, StackMode, Window};
use x11rb::rust_connection::RustConnection;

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

    fn numbers(&self, window: Window, name: &str) -> Vec<u32> {
        let read = || {
            let reply = self.c.get_property(false, window, self.atom(name)?, AtomEnum::ANY, 0, 4096).ok()?.reply().ok()?;
            Some(reply.value32()?.collect())
        };
        read().unwrap_or_default()
    }

    fn ours(&self, pid: u32) -> Vec<Window> {
        let all = self.numbers(self.root, "_NET_CLIENT_LIST");
        all.into_iter().filter(|w| self.numbers(*w, "_NET_WM_PID").first() == Some(&pid)).collect()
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
    Some(Display::open()?.ours(pid.try_into().ok()?))
}

/// Whether the window is minimized. `None` when it is gone or nobody can tell.
pub fn hidden(pid: i32, window: u32) -> Option<bool> {
    let d = Display::open()?;
    d.ours(pid.try_into().ok()?).contains(&window).then_some(())?;
    Some(d.numbers(window, "_NET_WM_STATE").contains(&d.atom("_NET_WM_STATE_HIDDEN")?))
}

/// Brings a minimized window back underneath everything else, and leaves the keyboard where it was.
pub fn wake(pid: i32, window: u32) -> bool {
    let run = || {
        let d = Display::open()?;
        d.ours(pid.try_into().ok()?).contains(&window).then_some(())?;
        let active = d.numbers(d.root, "_NET_ACTIVE_WINDOW").first().copied().filter(|w| *w != 0 && *w != window);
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

/// Asks one window to close, as its own close button would.
pub fn close(pid: i32, window: u32) -> bool {
    let run = || {
        let d = Display::open()?;
        d.ours(pid.try_into().ok()?).contains(&window).then_some(())?;
        d.ask(window, "_NET_CLOSE_WINDOW", [0, 2, 0, 0, 0])
    };
    run().is_some()
}

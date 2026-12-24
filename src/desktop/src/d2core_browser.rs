//! Only the local toolbar has IPC. The remote page cannot request an import.
use super::{parse_entry, Action, Result, GUIDE_SITES};
use tao::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    window::{Window, WindowBuilder},
};
use url::Url;
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder};

pub enum Command {
    Toolbar(String),
    Navigate(String),
}

fn allowed(raw: &str) -> bool {
    Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https" && matches!(u.host_str(), Some("www.d2core.com" | "d2core.com"))
            && u.port().is_none() && u.username().is_empty() && u.password().is_none()
    })
}

// Match the current top-level URL, not the last page that finished loading.
// Keep only the public build identity and one-based variant.
fn planner(raw: &str) -> Option<String> {
    if !allowed(raw) { return None; }
    let mut u = Url::parse(raw).ok()?;
    if u.path() == "/d4/planner/" { u.set_path("/d4/planner"); }
    let (id, index) = parse_entry(u.as_str()).ok()?;
    let variant = index.map(|i| format!("&var={}", i + 1)).unwrap_or_default();
    Some(format!("https://www.d2core.com/d4/planner?bd={id}{variant}"))
}

fn bounds(window: &Window) -> (Rect, Rect) {
    let size = window.inner_size();
    let bar = (56.0 * window.scale_factor()).round() as u32;
    let rect = |y: u32, h: u32| Rect {
        position: PhysicalPosition::new(0, y as i32).into(),
        size: PhysicalSize::new(size.width.max(1), h.max(1)).into(),
    };
    (rect(0, bar), rect(bar, size.height.saturating_sub(bar)))
}

pub struct Browser {
    toolbar: WebView,
    page: WebView,
    pub window: Window,
    last_state: String,
}

impl Browser {
    pub fn new(events: &EventLoopWindowTarget<Action>, ctx: &mut WebContext, tx: EventLoopProxy<Action>) -> Result<Self> {
        let window = WindowBuilder::new().with_title("暗黑核攻略 · HongHUD")
            .with_visible(false).with_inner_size(LogicalSize::new(1180., 780.))
            .with_min_inner_size(LogicalSize::new(650., 460.)).build(events)?;
        let (top, body) = bounds(&window);
        let buttons = tx.clone();
        let toolbar = WebViewBuilder::new_with_web_context(ctx)
            .with_bounds(top).with_html(include_str!("../web/d2core_browser.html"))
            .with_navigation_handler(|s| s == "about:blank" || s.starts_with("data:text/html"))
            .with_new_window_req_handler(|_,_| NewWindowResponse::Deny)
            .with_ipc_handler(move |r| {
                let _ = buttons.send_event(Action::Browser(Command::Toolbar(r.body().clone())));
            }).build_as_child(&window)?;
        let page = WebViewBuilder::new_with_web_context(ctx)
            .with_bounds(body).with_url(GUIDE_SITES[0])
            .with_navigation_handler(|s| allowed(&s))
            .with_download_started_handler(|_,_| false)
            .with_new_window_req_handler(move |s,_| {
                if allowed(&s) {
                    let _ = tx.send_event(Action::Browser(Command::Navigate(s)));
                }
                NewWindowResponse::Deny
            }).build_as_child(&window)?;
        Ok(Self {toolbar, page, window, last_state: String::new()})
    }

    pub fn resize(&self) {
        let (top, body) = bounds(&self.window);
        let _ = self.toolbar.set_bounds(top);
        let _ = self.page.set_bounds(body);
    }

    pub fn show(&mut self) {
        self.window.set_minimized(false);
        self.window.set_visible(true);
        self.window.set_focus();
        self.resize();
        self.last_state.clear();
    }

    pub fn refresh(&mut self) {
        if !self.window.is_visible() { return; }
        let target = self.page.url().ok().and_then(|s| planner(&s));
        let state = serde_json::json!([target, self.page.can_go_back().unwrap_or(false),
            self.page.can_go_forward().unwrap_or(false)]).to_string();
        if state != self.last_state {
            let _ = self.toolbar.evaluate_script(&format!("render(...{state})"));
            self.last_state = state;
        }
    }

    pub fn command(&mut self, cmd: Command) -> Option<String> {
        if !self.window.is_visible() { return None; }
        match cmd {
            Command::Navigate(s) => { let _ = self.page.load_url(&s); }
            Command::Toolbar(s) => match s.as_str() {
                "ready" => self.last_state.clear(),
                "back" => { let _ = self.page.go_back(); }
                "forward" => { let _ = self.page.go_forward(); }
                "home" => { let _ = self.page.load_url(GUIDE_SITES[0]); }
                "refresh" => { let _ = self.page.reload(); }
                _ => {
                    let expected = s.strip_prefix("import:")?;
                    let current = planner(&self.page.url().ok()?)?;
                    if current == expected { return Some(current); }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_only_imports_public_planners() {
        let link = "https://www.d2core.com/d4/planner?bd=aB_7&var=3";
        assert_eq!(planner("https://d2core.com/d4/planner/?var=3&bd=aB_7&ref=a#x").as_deref(),Some(link));
        for bad in [GUIDE_SITES[0],"https://www.d2core.com/d4/planner?bd=A&var=0",
            "https://www.d2core.com.other.test/d4/planner?bd=A","https://user@d2core.com/d4/planner?bd=A",
            "http://d2core.com/d4/planner?bd=A","file:///d4/planner?bd=A"] {
            assert_eq!(planner(bad),None);
        }
    }
}

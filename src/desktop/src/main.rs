#![windows_subsystem = "windows"]

mod ai_advisor;
mod game_knowledge;
mod gear_diagnostics;
mod build_cache;
#[path = "../../shared/character_snapshot.rs"]
mod character_snapshot;
mod character_store;
mod d2core_browser;
mod guide_import;
mod platform;
use platform::Source;
mod shelf;
mod hero_guides;
mod panel_art;
mod target_card;
#[path = "../../shared/card_event.rs"]
mod card_event;
#[path = "../../shared/panel_assets.rs"]
mod panel_assets;
// A snapshot must be readable by the overlay before it can replace the cache.
#[allow(dead_code)]
#[path = "../../shared/build_data/mod.rs"]
mod build_data;
#[cfg(test)]
mod selection_tests;
mod diagnostics;
#[path = "../../shared/diagnostics/log.rs"]
mod diagnostics_log;
#[path = "../../shared/diagnostics/settings.rs"]
mod diagnostics_settings;
#[path = "../../shared/hellwyrm_data.rs"]
mod hellwyrm_data;
mod overlay_states;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use build_cache::Request;
use diagnostics::Diagnostics;
use diagnostics_log::Level;
use serde_json::{json, Value};
use std::{
    error::Error,
    fs, io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};
use tao::{
    dpi::{LogicalSize, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::{Icon, WindowBuilder},
};
use url::Url;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

mod update;
mod world_boss;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
enum Action {
    Browser(d2core_browser::Command),
    Update(Value),
    Panel(String),
    Import(u64, String),
    Verification(u64),
    ImportProgress(u64, &'static str),
    AgentsDetected(ai_advisor::AgentScanReport),
    AdviceProgress {
        ticket: u64,
        line: String,
    },
    AdviceDone {
        ticket: u64,
        ok: bool,
        answer: String,
        sources: Vec<(String, String)>,
    },
}

struct Pending {
    ticket: u64,
    id: String,
    request: Request,
    started: Instant,
}

impl Pending {
    fn response(slot: &mut Option<Self>, ticket: u64) -> Option<Self> {
        slot.take_if(|request| request.ticket == ticket)
    }
}

// explorer.exe turns a URL containing a query string into a path and opens a
// folder window. The shell's URL handler receives the full address verbatim
// and hands it to the default browser.
fn open_url(url: &str) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let verb = wide("open");
    let target = wide(url);
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}

#[test]
fn url_handler_preserves_query_string() {
    let url = "https://www.d2core.com/d4/planner?bd=25xA&var=6";
    let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    assert_eq!(String::from_utf16(&wide[..wide.len() - 1]).unwrap(), url);
}

fn parse_entry(s: &str) -> Result<(String, Option<usize>)> {
    let s = s.trim();
    if build_cache::valid_id(s) {
        return Ok((s.into(), None));
    }
    let url = Url::parse(s).map_err(|_| "请输入暗黑核配装编号或公开分享链接")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty() || url.password().is_some() || url.port().is_some()
        || !matches!(url.host_str(), Some("www.d2core.com" | "d2core.com"))
        || url.path() != "/d4/planner"
    {
        return Err("请输入暗黑核公开配装链接或编号".into());
    }
    let query = |k| {
        url.query_pairs()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.into_owned())
    };
    let id = query("bd").filter(|v| build_cache::valid_id(v)).ok_or("缺少配装编号")?;
    let index = query("var").map(|v| {
        v.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or("方案编号必须从 1 开始")
    }).transpose()?;
    Ok((id, index))
}

#[test]
fn planner_links_number_variants_from_one() {
    let link = "https://www.d2core.com/d4/planner?bd=25BM";
    assert_eq!(parse_entry(link).unwrap(), ("25BM".into(), None));
    for (number, index) in [(1, 0), (5, 4)] {
        assert_eq!(parse_entry(&format!("{link}&var={number}")).unwrap(), ("25BM".into(), Some(index)));
    }
    for invalid in ["", "0", "-1", "五"] {
        assert!(parse_entry(&format!("{link}&var={invalid}")).is_err());
    }
}

fn atomic_bytes(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("pending");
    fs::write(&tmp, data)?;
    fs::rename(tmp, path)
}
fn atomic(path: &Path, data: &Value) -> io::Result<()> {
    atomic_bytes(path, &serde_json::to_vec(data)?)
}
struct Engine {
    root: PathBuf,
    home: PathBuf,
    session: PathBuf,
    child: Option<Child>,
    revision: u64,
    key: u64,
    saved_variant: Option<usize>,
    cache_error: Option<io::Error>,
    start_error: Option<io::Error>,
}
impl Engine {
    fn publish(&mut self, b: &Value, i: usize, new: bool) -> Result<()> {
        if i >= b["variants"].as_array().ok_or("配装缺少变体")?.len() {
            return Err("变体不存在".into());
        }
        let revision = self.revision + 1;
        let key = if new { revision } else { self.key };
        // A guide edit or selection is not a visibility command. Once running,
        // the overlay owns F9/tray changes, including ones not yet reported.
        let mut s = json!({"revision":revision,"build_key":key.to_string(),"build":b,"variant":i,"affix_style":"wash"});
        if self.revision == 0 { s["visible"] = json!(true); }
        atomic(&self.session.join("selection.json"), &s)?;
        self.revision = revision;
        self.key = key;
        Ok(())
    }
    fn select(&mut self, b: &Value, i: usize, new: bool) -> Result<()> {
        self.publish(b, i, new)?;
        self.remember(b, i);
        // Keep the imported plans browsable and restartable even if the engine is absent.
        self.start_error = self.ensure_running().err();
        Ok(())
    }
    fn ensure_running(&mut self) -> io::Result<()> {
        if self
            .child
            .as_mut()
            .map(|c| c.try_wait())
            .transpose()?
            .flatten()
            .is_some()
        {
            self.child = None;
        }
        if self.child.is_none() {
            let stop = self.session.join("stop");
            if stop.exists() {
                fs::remove_file(stop)?;
            }
            self.child = Some(
                Command::new(self.root.join("bin/HongHUD-Overlay.exe"))
                    .arg("--desktop")
                    .arg(&self.session)
                    .current_dir(&self.root)
                    .spawn()?,
            );
        }
        Ok(())
    }
    fn remember(&mut self, build: &Value, variant: usize) {
        // A disk error must not roll the panel back after the overlay has switched.
        self.saved_variant = Some(variant);
        self.cache_error = build_cache::remember(&self.home, build, variant).err();
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = fs::write(self.session.join("stop"), []);
            let deadline = Instant::now() + Duration::from_millis(800);
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}
const GUIDE_SITES: [&str; 5] = [
    "https://www.d2core.com/d4/builds",
    "https://maxroll.gg/d4/build-guides",
    "https://d4builds.gg/",
    "https://mobalytics.gg/diablo-4/builds",
    "https://infinitybuilds.gg/zh/builds",
];

fn panel_document() -> String {
    let styles = include_str!("../web/panel.css").replace("__CITADEL__", &STANDARD.encode(include_bytes!("../web/citadel.jpg")));
    include_str!("../web/panel.html")
        .replace("__BRAND_ICON__", &STANDARD.encode(include_bytes!("../../../brand/variants-3d-open/app-black.svg")))
        .replace(
            "__WORDMARK__",
            &STANDARD.encode(
                include_str!("../../../brand/variants-3d-open/wordmark.svg")
                    .replace("#111111", "#f5f6f8")
                    .replace("#e60012", "#ff2e40"),
            ),
        )
        .replace("__APP_VERSION__", update::VERSION)
        .replace("/* PANEL_CSS */", &styles)
        .replace(
            "/* PANEL_JS */",
            &concat!(include_str!("../web/panel.js"),"\n",include_str!("../web/target_card.js"))
                .replace("/* OVERLAY_STATES */", &overlay_states::script()),
        )
}
fn ui(panel: &WebView, js: &str) {
    let _ = panel.evaluate_script(js);
}
fn message(panel: &WebView, s: &str, busy: bool) {
    ui(panel, &format!("feedback({},{busy},{})", json!(s), !busy));
}
fn show_shelf(panel: &WebView, home: &Path, error: Option<&str>) {
    match shelf::list(home) {
        Ok(cards) => ui(panel,&format!("setShelf({},{})",json!(cards),json!(error))),
        Err(_) => ui(panel,"setShelf([], '无法读取攻略库，请检查本机数据目录。')"),
    }
}
fn show(panel: &WebView, engine: &Engine, b: &Value, i: usize, cached: bool) {
    let backup = if build_cache::complete(b) { None } else {
        build_cache::restore(&engine.home,b).map(|(previous, _)| previous["bd"].clone())
    };
    let (hints, plans) = build_cache::panel_guides(b);
    let class_hints = json!(hints);
    ui(panel, &format!("show({b},{i},{},{cached},{},{class_hints},{plans});cacheTargetCards({})", engine.key, json!(backup),engine.revision));
    show_shelf(panel, &engine.home, None);
}
fn build_error(diagnostics: &mut Diagnostics, panel: &WebView, error: impl std::fmt::Display) {
    diagnostics.record(Level::Error, "desktop_build_sync_failed", &error);
    message(panel, &error.to_string(), false);
}

#[cfg(test)]
fn planner_view(
    context: &mut WebContext,
    window: &tao::window::Window,
    tx: tao::event_loop::EventLoopProxy<Action>,
    ticket: u64,
    id: &str,
) -> wry::Result<WebView> {
    source_view(context,window,tx,ticket,&Source::parse(id).expect("validated test link"))
}
fn source_view(
    context: &mut WebContext,
    window: &tao::window::Window,
    tx: tao::event_loop::EventLoopProxy<Action>,
    ticket: u64,
    site: &Source,
) -> wry::Result<WebView> {
    let source=site.script();
    let allowed=site.clone();
    let host=site.load.host_str().unwrap().to_owned();
    WebViewBuilder::new_with_web_context(context)
        .with_url(site.load.as_str())
        .with_navigation_handler(move |s| allowed.accepts(&s))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_initialization_script(source)
        .with_ipc_handler(move |r| {
            if r.uri().host() == Some(host.as_str()) && r.body().len() < 4_000_000 {
                let event = match r.body().as_str() {
                    "guide:catalogs" => Action::ImportProgress(ticket, "已获取攻略，正在读取技能、装备与其他目录…"),
                    "guide:plans" => Action::ImportProgress(ticket, "正在整理方案并校验数据…"),
                    "guide:verify" => Action::Verification(ticket),
                    _ => Action::Import(ticket, r.body().clone()),
                };
                let _ = tx.send_event(event);
            }
        })
        .build(window)
}

fn run() -> Result<()> {
    let root = std::env::current_exe()?
        .parent()
        .ok_or("缺少程序目录")?
        .to_owned();
    if update::forward(&root) { return Ok(()); }
    let home = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("缺少本地应用数据目录")?
        .join("HongHUD-D4");
    fs::create_dir_all(&home)?;
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(home.join("desktop.lock"))
        .map_err(|_| "请关闭其他 HongHUD 窗口后重试")?;
    let session = home.join("session");
    fs::create_dir_all(&session)?;
    target_card::clear(&session);
    character_store::CharacterStoreManager::clear_session_files(&session);
    let old_status = session.join("status.json");
    if old_status.is_file() {
        fs::remove_file(old_status)?;
    }
    let mut diagnostics = Diagnostics::new(&home, &root, diagnostics_settings::environment_path().as_deref());
    diagnostics.record(Level::Info, "desktop_start", "Desktop started");
    let runtime = update::installation(&root).join("WebView2");
    if runtime.join("msedgewebview2.exe").is_file() {
        std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &runtime);
    }
    let mut context = WebContext::new(Some(home.join("webview")));
    let events = EventLoopBuilder::<Action>::with_user_event().build();
    let proxy = events.create_proxy();
    let window = WindowBuilder::new()
        .with_title("HongHUD · 洪哥暗黑4助手")
        .with_window_icon(Some(Icon::from_resource(1, None)?))
        .with_taskbar_icon(Some(Icon::from_resource(1, Some(PhysicalSize::new(64, 64)))?))
        .with_inner_size(LogicalSize::new(1240., 790.))
        .with_min_inner_size(LogicalSize::new(380., 480.))
        .build(&events)?;
    let remote_window = WindowBuilder::new().with_visible(false).with_inner_size(LogicalSize::new(900.,680.)).build(&events)?;
    let tx = proxy.clone();
    let panel_html = panel_document();
    let panel = WebViewBuilder::new_with_web_context(&mut context)
        .with_navigation_handler(|url| url == "about:blank" || url.starts_with("data:text/html"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_custom_protocol("hudart".into(), |_, request| panel_art::image(request.uri().path()))
        .with_html(&panel_html)
        .with_ipc_handler(move |r| {
            if r.body().len() <= 4096
                || (r.body().starts_with("{\"targetCard\":") && r.body().len() <= target_card::ipc_limit())
                || (r.body().starts_with("{\"advisor\":") && r.body().len() <= 262_144)
            {
                let _ = tx.send_event(Action::Panel(r.body().clone()));
            }
        })
        .build(&window)?;
    let mut engine = Engine {
        root,
        home: home.clone(),
        session,
        child: None,
        revision: 0,
        key: 0,
        saved_variant: None,
        cache_error: None,
        start_error: None,
    };
    let mut updating = false;
    let mut current = Value::Null;
    let mut seq = 0u64;
    let mut pending = None::<Pending>;
    let mut origin = None::<Source>;
    let mut offered = None::<(Value, bool)>;
    let mut removed: Vec<(String,Instant)> = Vec::new();
    let mut remote = None::<WebView>;
    let mut heroes = hero_guides::Memory::default();
    let mut next_status = Instant::now();
    let mut boss = world_boss::Timer::new(&home);
    let mut last_text = String::new();
    let mut startup = std::env::args().skip_while(|a| a != "--import").nth(1);
    let mut browser = None::<d2core_browser::Browser>;
    let mut characters = character_store::CharacterStoreManager::load(&home);
    let _ = characters.write_control(&engine.session);
    let mut ai_settings = ai_advisor::AiSettings::load(&home);
    let mut detected_agents = ai_advisor::AgentScanReport::default();
    let mut advice_ticket = 0u64;
    let mut advice_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>> = None;
    events.run(move |event,events,flow|{
        let _keep=(&window,&remote_window,&lock);
        *flow=ControlFlow::WaitUntil(Instant::now()+Duration::from_millis(250));
        match event{
            Event::WindowEvent{event:WindowEvent::CloseRequested,window_id,..} if window_id==remote_window.id()=>{
                remote_window.set_visible(false);
                pending=None; remote.take();
                message(&panel,"已取消网站验证，当前构筑保持不变。",false);
            }
            Event::WindowEvent{event:WindowEvent::CloseRequested,window_id,..} if window_id==window.id()=>{
                engine.stop();
                diagnostics.record(Level::Info, "desktop_exit", "Desktop closed");
                *flow=ControlFlow::Exit;
            }
            Event::UserEvent(Action::Update(status))=>{
                let state=status["state"].as_str().unwrap_or("error");
                updating=matches!(state,"progress"|"restart");
                if state=="restart" {
                    let id=status["message"].as_str().unwrap_or("");
                    if id.len()==32 && id.bytes().all(|b|b.is_ascii_hexdigit()) {
                        let approved=update::installation(&engine.root).join(".honghud-updates").join(id).join("approved");
                        if fs::write(approved, []).is_ok() {
                            engine.stop();
                            diagnostics.record(Level::Info, "desktop_exit", "Desktop closed for update");
                            *flow=ControlFlow::Exit; return;
                        }
                    }
                    updating=false;
                    ui(&panel,"updateStatus({state:'error',message:'安装目录不可写'})");
                }else{ui(&panel,&format!("updateStatus({status})"));}
            }
            Event::WindowEvent{event,window_id,..} if browser.as_ref().is_some_and(|b| b.window.id()==window_id)=>{
                if let Some(b)=browser.as_ref(){
                    match event {
                        WindowEvent::CloseRequested => b.window.set_visible(false),
                        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged{..} => b.resize(),
                        _=>{}
                    }
                }
            }
            Event::UserEvent(Action::Browser(cmd))=>{
                if let Some(b)=browser.as_mut(){
                    if let Some(link)=b.command(cmd){
                        b.window.set_visible(false);
                        window.set_minimized(false);
                        window.set_focus();
                        if pending.is_none() && offered.is_none() {
                            ui(&panel,&format!("readGuide({},true)",json!(link)));
                        }
                    }
                }
            }
            Event::UserEvent(Action::AgentsDetected(report)) => {
                detected_agents = report;
                ui(&panel, &format!("advisorAgents({})", json!(&detected_agents)));
            }
            Event::UserEvent(Action::AdviceProgress { ticket, line }) => {
                if ticket != advice_ticket { return; }
                ui(&panel, &format!("advisorProgress({})", json!(line)));
            }
            Event::UserEvent(Action::AdviceDone { ticket, ok, answer, sources }) => {
                if ticket != advice_ticket { return; }
                advice_cancel = None;
                ui(&panel, &format!("advisorResult({})", json!({
                    "ok": ok,
                    "answer": answer,
                    "sources": sources,
                })));
            }
            Event::UserEvent(Action::Panel(raw))=>{
                let Ok(cmd)=serde_json::from_str::<Value>(&raw) else{return;};
                if cmd.get("advisor").is_some() {
                    let action = cmd["advisor"].as_str().unwrap_or("");
                    let prompt_opts = |c: &Value| ai_advisor::PromptOptions {
                        detail: c["detail"].as_str().unwrap_or("comparison").to_owned(),
                        focus: c["focus"].as_str().unwrap_or("full").to_owned(),
                        focus_slot: c["focusSlot"].as_str().map(str::to_owned),
                        question: c["question"].as_str().unwrap_or("").to_owned(),
                        web_search: c["webSearch"].as_bool().unwrap_or(false),
                        history: serde_json::from_value(c["history"].clone()).unwrap_or_default(),
                    };
                    let current_opt = (!current.is_null()).then_some(&current);
                    let variant_idx = engine.saved_variant.unwrap_or(0);
                    match action {
                        "state" => {
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorSettings({})", ai_settings.ui_state()));
                            ui(&panel, &format!("advisorAgents({})", json!(&detected_agents)));
                            let diag = gear_diagnostics::evaluate_character(characters.active_profile(), current_opt, variant_idx);
                            ui(&panel, &format!("advisorDiagnostics({})", json!(&diag)));
                        }
                        "toolboxInit" => {
                            ui(
                                &panel,
                                &format!(
                                    "advisorToolbox({})",
                                    json!({
                                        "knowledge": game_knowledge::ui_payload(),
                                        "bosses": gear_diagnostics::boss_catalog_json(),
                                    })
                                ),
                            );
                        }
                        "enchantPool" => {
                            let cls = cmd["className"].as_str().unwrap_or("Sorcerer");
                            let item_type = cmd["itemType"].as_str().unwrap_or("Ring");
                            let pool = gear_diagnostics::query_enchant_pool_json(cls, item_type);
                            ui(&panel, &format!("advisorEnchantPool({})", json!(&pool)));
                        }
                        "equipCandidate" => {
                            let msg = match characters.equip_candidate() {
                                Ok(ok) => ok,
                                Err(err) => err,
                            };
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            let diag = gear_diagnostics::evaluate_character(characters.active_profile(), current_opt, variant_idx);
                            ui(&panel, &format!("advisorDiagnostics({})", json!(&diag)));
                            ui(&panel, &format!("advisorToast({})", json!(msg)));
                        }
                        "scanAgents" => {
                            ai_advisor::start_agent_scan(proxy.clone());
                        }
                        "selectAgent" => {
                            let agent_id = cmd["agentId"].as_str().unwrap_or("auto").trim();
                            let mut next = ai_settings.clone();
                            next.selected_agent_id = if agent_id.is_empty() { "auto".to_owned() } else { agent_id.to_owned() };
                            let msg = match next.save(&home) {
                                Ok(()) => {
                                    ai_settings = next;
                                    "已更新默认 AI 诊断引擎。".to_owned()
                                }
                                Err(e) => e,
                            };
                            ui(&panel, &format!("advisorSettings({})", ai_settings.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(msg)));
                        }
                        "toggleRecording" => {
                            characters.recording_gear = cmd["on"].as_bool().unwrap_or(!characters.recording_gear);
                            let _ = characters.write_control(&engine.session);
                            let note = if characters.recording_gear {
                                if !current.is_null() && engine.child.is_none() {
                                    engine.start_error = engine.ensure_running().err();
                                }
                                if current.is_null() {
                                    "已开启录制状态；请先打开任意攻略以启动游戏内识别引擎，再进游戏按 C 悬停已穿装备。"
                                } else {
                                    "已开启已穿装备录制：切回游戏按 C 逐个悬停装备即可自动收录。"
                                }
                            } else {
                                "已停止录制已穿装备。"
                            };
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(note)));
                        }
                        "startPageScan" => {
                            characters.page_scan_until_ms = character_snapshot::now_unix_ms() + 60_000;
                            let _ = characters.write_control(&engine.session);
                            if !current.is_null() && engine.child.is_none() {
                                engine.start_error = engine.ensure_running().err();
                            }
                            let note = if current.is_null() {
                                "已开启 60 秒扫描状态；请先打开任意攻略以启动识别引擎。"
                            } else {
                                "已开启 60 秒自动采集：请切回游戏依次打开护身符、技能、巅峰、战争计划或雇佣兵页面。"
                            };
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(note)));
                        }
                        "stopPageScan" => {
                            characters.page_scan_until_ms = 0;
                            let _ = characters.write_control(&engine.session);
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, "advisorToast('已停止自动采集角色页。')");
                        }
                        "scanPageNow" => {
                            characters.scan_page_ticket += 1;
                            let _ = characters.write_control(&engine.session);
                            let note = if current.is_null() {
                                "请先打开任意攻略以启动识别引擎。"
                            } else {
                                if engine.child.is_none() {
                                    engine.start_error = engine.ensure_running().err();
                                }
                                "已发送当前页扫描请求，请保持游戏画面在前台。"
                            };
                            ui(&panel, &format!("advisorToast({})", json!(note)));
                        }
                        "selectProfile" => {
                            let res = characters.select_profile(cmd["id"].as_str().unwrap_or(""));
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            if let Err(e) = res { ui(&panel, &format!("advisorToast({})", json!(e))); }
                        }
                        "createProfile" => {
                            let name = cmd["name"].as_str().unwrap_or("");
                            let class = cmd["className"].as_str().unwrap_or("");
                            let res = characters.create_profile(name, class);
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(res.err().unwrap_or_else(|| "已新建角色档案。".into()))));
                        }
                        "renameProfile" => {
                            let res = characters.rename_profile(cmd["name"].as_str().unwrap_or(""));
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(res.err().unwrap_or_else(|| "已更新角色名称。".into()))));
                        }
                        "deleteProfile" => {
                            let res = characters.delete_profile(cmd["id"].as_str().unwrap_or(""));
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(res.err().unwrap_or_else(|| "已删除角色档案。".into()))));
                        }
                        "clearProfile" => {
                            let res = characters.clear_active_profile();
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(res.err().unwrap_or_else(|| "已清空当前角色快照。".into()))));
                        }
                        "toggleLock" => {
                            let res = characters.toggle_lock(cmd["slot"].as_str().unwrap_or(""));
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            if let Err(e) = res { ui(&panel, &format!("advisorToast({})", json!(e))); }
                        }
                        "swapSlots" => {
                            let left = cmd["left"].as_str().unwrap_or("戒指一");
                            let right = cmd["right"].as_str().unwrap_or("戒指二");
                            let res = characters.swap_slots(left, right);
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(res.err().unwrap_or_else(|| format!("已互换 {left} 与 {right}。")))));
                        }
                        "deleteSlot" => {
                            let res = characters.delete_slot(cmd["slot"].as_str().unwrap_or(""));
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            if let Err(e) = res { ui(&panel, &format!("advisorToast({})", json!(e))); }
                        }
                        "upsertSlot" => {
                            let parsed = serde_json::from_value::<character_snapshot::EquippedItemSnapshot>(cmd["item"].clone());
                            let msg = match parsed {
                                Ok(item) => characters.upsert_slot(item).err().unwrap_or_else(|| "已保存部位信息。".into()),
                                Err(_) => "装备字段格式无效。".into(),
                            };
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(msg)));
                        }
                        "saveSections" => {
                            let kind = cmd["kind"].as_str().unwrap_or("");
                            let text = cmd["text"].as_str().unwrap_or("");
                            let res = characters.save_section(kind, text);
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(res.err().unwrap_or_else(|| "已保存配置内容。".into()))));
                        }
                        "editDraft" => {
                            characters.edit_draft(cmd["kind"].as_str().unwrap_or(""), cmd["text"].as_str().unwrap_or(""));
                        }
                        "confirmDraft" => {
                            let kind = cmd["kind"].as_str().unwrap_or("");
                            let text = cmd["text"].as_str();
                            let res = characters.confirm_draft(kind, text);
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(res.err().unwrap_or_else(|| "草稿已确认并追加到角色配置。".into()))));
                        }
                        "discardDraft" => {
                            characters.discard_draft(cmd["kind"].as_str().unwrap_or(""));
                            ui(&panel, &format!("advisorState({})", characters.ui_state()));
                            ui(&panel, "advisorToast('已丢弃该页草稿。')");
                        }
                        "previewPrompt" => {
                            let prompt = ai_advisor::build_prompt(characters.active_profile(), current_opt, variant_idx, &prompt_opts(&cmd));
                            ui(&panel, &format!("advisorPreview({})", json!(prompt)));
                        }
                        "copyPrompt" => {
                            let prompt = ai_advisor::build_prompt(characters.active_profile(), current_opt, variant_idx, &prompt_opts(&cmd));
                            let msg = match ai_advisor::copy_text_to_clipboard(&prompt) {
                                Ok(()) => "已复制诊断包到剪贴板，可直接粘贴给任意 AI。".to_owned(),
                                Err(e) => e,
                            };
                            ui(&panel, &format!("advisorPreview({})", json!(prompt)));
                            ui(&panel, &format!("advisorToast({})", json!(msg)));
                        }
                        "openAi" => {
                            let target = cmd["target"].as_str().unwrap_or("chatgpt");
                            let prompt = ai_advisor::build_prompt(characters.active_profile(), current_opt, variant_idx, &prompt_opts(&cmd));
                            let msg = match ai_advisor::copy_text_to_clipboard(&prompt) {
                                Ok(()) => match ai_advisor::open_web_ai(target) {
                                    Ok(note) => note.to_owned(),
                                    Err(e) => e,
                                },
                                Err(e) => e,
                            };
                            ui(&panel, &format!("advisorToast({})", json!(msg)));
                        }
                        "runCodex" | "runSelectedAgent" => {
                            if let Some(old) = advice_cancel.take() { old.store(true, std::sync::atomic::Ordering::Relaxed); }
                            advice_ticket += 1;
                            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                            advice_cancel = Some(std::sync::Arc::clone(&cancel));
                            let opts = prompt_opts(&cmd);
                            let prompt = ai_advisor::build_prompt(characters.active_profile(), current_opt, variant_idx, &opts);
                            ui(&panel, "advisorBusy(true, '正在启动所选 AI 引擎进行诊断，可切回游戏继续…')");
                            ai_advisor::start_agent(
                                advice_ticket,
                                ai_settings.clone(),
                                detected_agents.agents.clone(),
                                prompt,
                                opts.web_search,
                                cancel,
                                proxy.clone(),
                            );
                        }
                        "runApi" => {
                            if let Some(old) = advice_cancel.take() { old.store(true, std::sync::atomic::Ordering::Relaxed); }
                            advice_ticket += 1;
                            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                            advice_cancel = Some(std::sync::Arc::clone(&cancel));
                            let prompt = ai_advisor::build_prompt(characters.active_profile(), current_opt, variant_idx, &prompt_opts(&cmd));
                            ui(&panel, "advisorBusy(true, '正在请求配置的 AI API…')");
                            ai_advisor::start_api(advice_ticket, ai_settings.clone(), prompt, cancel, proxy.clone());
                        }
                        "cancelAdvice" => {
                            if let Some(old) = advice_cancel.take() { old.store(true, std::sync::atomic::Ordering::Relaxed); }
                            advice_ticket += 1;
                            ui(&panel, "advisorBusy(false, '已取消本次诊断。')");
                        }
                        "saveAiSettings" => {
                            let url = cmd["apiBaseUrl"].as_str().unwrap_or("").trim().to_owned();
                            let model = cmd["apiModel"].as_str().unwrap_or("").trim().to_owned();
                            let key = cmd["apiKey"].as_str().map(str::trim);
                            let mut next = ai_settings.clone();
                            next.api_base_url = if url.is_empty() { ai_advisor::AiSettings::default().api_base_url } else { url };
                            next.api_model = if model.is_empty() { ai_advisor::AiSettings::default().api_model } else { model };
                            if let Some(k) = key.filter(|s| !s.is_empty()) {
                                next.api_key = k.to_owned();
                            }
                            let msg = match next.save(&home) {
                                Ok(()) => { ai_settings = next; "已保存 API 直连配置。".to_owned() }
                                Err(e) => e,
                            };
                            ui(&panel, &format!("advisorSettings({})", ai_settings.ui_state()));
                            ui(&panel, &format!("advisorToast({})", json!(msg)));
                        }
                        "openSourceUrl" => {
                            if let Some(url) = cmd["url"].as_str().filter(|u| u.starts_with("https://")) {
                                let _ = open_url(url);
                            }
                        }
                        _ => {}
                    }
                    if matches!(
                        action,
                        "selectProfile" | "createProfile" | "renameProfile" | "deleteProfile" | "clearProfile" | "toggleLock" | "swapSlots" | "deleteSlot" | "upsertSlot"
                    ) {
                        let diag = gear_diagnostics::evaluate_character(characters.active_profile(), current_opt, variant_idx);
                        ui(&panel, &format!("advisorDiagnostics({})", json!(&diag)));
                    }
                    return;
                }
                if cmd.get("targetCard").is_some(){
                    target_card::save(&engine,&current,&cmd);
                    return;
                }
                if cmd.get("build_key").is_some() && cmd["build_key"]!=engine.key {return;}
                if let Some(visit)=cmd["linkHero"].as_u64(){
                    if let Some(i)=engine.saved_variant.filter(|i|cmd["variant"]==*i && cmd["build_key"]==engine.key) {
                        let ok=heroes.link(&home,visit,&current,i).is_ok();
                        ui(&panel,&format!("heroNotice({})",json!(if ok {"已记住攻略和方案"} else {"未保存，请重新确认角色或攻略"})));
                    }
                    return;
                }
                let ready=cmd["ready"]==true;
                if cmd["browseD2Core"]==true {
                    if pending.is_some() || offered.is_some() {return;}
                    if browser.is_none(){
                        match d2core_browser::Browser::new(events,&mut context,proxy.clone()){
                            Ok(b)=>browser=Some(b),
                            Err(e)=>{
                                diagnostics.record(Level::Error,"d2core_browser_failed",&e.to_string());
                                message(&panel,"内置浏览器启动失败，请用下方暗黑核链接打开网页。",false);
                            }
                        }
                    }
                    if let Some(b)=browser.as_mut(){b.show();}
                    return;
                }
                if let Some(url) = cmd["guideSite"].as_str() {
                    if GUIDE_SITES.contains(&url) && !open_url(url) {
                        ui(&panel, "$('feedback').textContent='无法打开浏览器，请右键复制平台链接。'");
                    }
                    return;
                }
                if let Some(locale @ ("enUS" | "zhCN"))=cmd["gameLanguage"].as_str() {
                    if atomic_bytes(&home.join("game-language.txt"),locale.as_bytes()).is_err(){
                        message(&panel,"语言设置未能保存，本次选择仍有效。",false);
                    }
                    return;
                }
                if ready || cmd.get("boss").is_some() {
                    boss.command(&panel, &cmd);
                    if !ready { return; }
                }
                if ready || cmd["update"].is_string() {
                    if update::configured() && !updating {
                        updating=true;
                        update::start(engine.root.clone(),home.clone(),cmd["update"]=="install",proxy.clone());
                    } else if !update::configured() {
                        ui(&panel,"updateStatus({state:'disabled'})");
                    }
                    if !ready {return;}
                }
                if ready {
                    ui(&panel, panel_art::CATALOGS);
                    let english=fs::read_to_string(home.join("game-language.txt")).is_ok_and(|s|s=="enUS");
                    ui(&panel,&format!("loadLanguagePack('{}',{english})",STANDARD.encode(include_bytes!("../../../data/import-enUS.json.gz"))));
                    ui(&panel,&format!("diagnosticsSettings({})",diagnostics.panel_state(None)));
                    ui(&panel,&format!("advisorState({})",characters.ui_state()));
                    ui(&panel,&format!("advisorSettings({})",ai_settings.ui_state()));
                    // Warm up heavy JSON catalogs off the Win32 UI thread so first AI click is instant.
                    std::thread::spawn(|| {
                        gear_diagnostics::warm_up();
                        game_knowledge::warm_up();
                    });
                    ai_advisor::start_agent_scan(proxy.clone());
                    if engine.root.join("approved").is_file() && update::installation(&engine.root)!=engine.root {
                        let _=fs::write(engine.root.join("ready"),[]);
                    }
                    // Load offline first. Never use a cached index to fetch a newer revision.
                    if let Some((b,i))=build_cache::startup(&home) {
                        match engine.select(&b,i,true) {
                            Ok(())=>{show(&panel,&engine,&b,i,true);current=b;},
                            Err(e)=>build_error(&mut diagnostics,&panel,e)
                        }
                    }
                    let init_diag = gear_diagnostics::evaluate_character(characters.active_profile(), (!current.is_null()).then_some(&current), engine.saved_variant.unwrap_or(0));
                    ui(&panel,&format!("advisorDiagnostics({})",json!(&init_diag)));
                    if current.is_null() { show_shelf(&panel, &home, None); }
                    if let Some(input)=startup.take(){let _=proxy.send_event(Action::Panel(json!({"import":input}).to_string()));}
                }else if let Some(id)=cmd["guide"].as_str() {
                    if pending.is_some() || offered.is_some() {
                        show_shelf(&panel,&home,Some("请先完成或取消导入。"));
                        return;
                    }
                    match cmd["action"].as_str() {
                        Some("history") => match shelf::history(&home,id) {
                            Ok(rows)=>ui(&panel,&format!("historyList({},{})",json!(id),json!(rows))),
                            Err(_)=>show_shelf(&panel,&home,Some("无法读取历史版本")),
                        },
                        Some("version") => {
                            let Some((b,i))=cmd["stamp"].as_u64().and_then(|n|shelf::version(&home,id,n)) else {
                                show_shelf(&panel,&home,Some("历史版本已失效"));return;
                            };
                            let Some((old,j))=shelf::open(&home,id) else{return};
                            seq+=1;
                            ui(&panel,&format!("previewGuide({seq},{b},{i},false,true,{old},{j},true)"));
                            offered=Some((b,false));
                        }
                        Some("source" | "article") if build_cache::valid_id(id) => {
                            let saved=if current["bd"]==id {
                                Some((current.clone(),engine.saved_variant.unwrap_or(0)))
                            }else{shelf::open(&home,id)};
                            let link=saved.and_then(|(b,i)|if cmd["action"]=="article" {
                                Source::article_url(&b["source"]["articleUrl"])
                            }else{Source::saved(&b).ok().map(|s|s.link(&b,i))});
                            if !link.is_some_and(|url|open_url(url.as_str())){
                                show_shelf(&panel,&home,Some("无法打开原攻略，请复制链接。"));
                            }
                        }
                        Some("note") => {
                            let result=shelf::note(&home,id,cmd["text"].as_str().unwrap_or_default());
                            show_shelf(&panel,&home,result.err().map(|_|"备注保存失败"));
                        }
                        Some("undo") if removed.iter().any(|(key,_)|key==id) => {
                            let result=shelf::undo(&home,id);
                            if result.is_ok(){removed.retain(|(key,_)|key!=id);}
                            show_shelf(&panel,&home,result.err().map(|_|"无法撤销，攻略可能已重新导入"));
                        }
                        Some("open") => {
                            let Some((b,i))=shelf::open(&home,id) else {
                                show_shelf(&panel,&home,Some("此攻略的本机数据已损坏，请重新导入。"));
                                return;
                            };
                            match engine.select(&b,i,true) {
                                Ok(())=>{last_text.clear();show(&panel,&engine,&b,i,true);current=b;},
                                Err(e)=>build_error(&mut diagnostics,&panel,e),
                            }
                        }
                        Some("move") if cmd["on"].is_boolean() && cmd["after"].is_boolean()
                            && (cmd["anchor"].is_null() || cmd["anchor"].is_string()) => {
                            let anchor=cmd["anchor"].as_str().map(|key|(key,cmd["after"]==true));
                            let result=shelf::reposition(&home,id,cmd["on"]==true,anchor);
                            show_shelf(&panel,&home,result.err().map(|_|"排序未保存，请检查攻略库或重试。"));
                        }
                        Some("star") if cmd["on"].is_boolean() => {
                            let result=shelf::star(&home,id,cmd["on"]==true);
                            show_shelf(&panel,&home,result.err().map(|_|"收藏状态未保存，请检查写入权限。"));
                        }
                        Some("forget") if current["bd"]!=id => {
                            let result=shelf::forget(&home,id);
                            if result.is_ok(){
                                removed.retain(|(key,_)|key!=id);
                                removed.push((id.into(),Instant::now()));
                                ui(&panel,&format!("removedGuide({})",json!(id)));
                            }
                            show_shelf(&panel,&home,result.err().map(|_|"无法移除该攻略。"));
                        }
                        _=>{}
                    }
                }else if cmd["open_scene_reports"] == true {
                    let dir = home.join(diagnostics_settings::SNAPSHOTS);
                    if fs::create_dir_all(&dir).is_err() || !open_url(&dir.to_string_lossy()) {
                        ui(&panel, &format!("diagnosticsSettings({})",
                            diagnostics.panel_state(Some("无法打开诊断目录".into()))));
                    }
                }else if [diagnostics_settings::SNAPSHOT_KEY, diagnostics_settings::BOSS_PLAY_KEY,
                    diagnostics_settings::DETAILS_KEY, diagnostics_settings::MINI_KEY,
                    diagnostics_settings::WORLD_KEY, diagnostics_settings::ENABLED_KEY,
                    diagnostics_settings::MAX_MB_KEY].iter().any(|&key| cmd.get(key).is_some()) {
                    let error = diagnostics.update(&cmd);
                    ui(&panel,&format!("diagnosticsSettings({})",diagnostics.panel_state(error)));
                }else if cmd["restore"]==true && cmd["build_key"]==engine.key
                    && !build_cache::complete(&current) && pending.is_none() && offered.is_none() {
                    let Some((b,i))=build_cache::restore(&home,&current) else{
                        message(&panel,"完整缓存已不可用，当前配装保持不变。",false);
                        return;
                    };
                    match engine.select(&b,i,true) {
                        Ok(())=>{show(&panel,&engine,&b,i,true);current=b;},
                        Err(e)=>build_error(&mut diagnostics,&panel,e)
                    }
                }else if cmd["paste_guide"]==true {
                    match guide_import::clipboard_text() {
                        Some(text)=>ui(&panel,&format!("pasteGuide({})",json!(text))),
                        None=>ui(&panel,"feedback('没有可用的文本，请复制攻略链接或编号后重试。',false,true)"),
                    }
                }else if cmd["cancel_import"]==true {
                    remote_window.set_visible(false);
                    seq+=1;
                    pending=None;
                    offered=None;
                    remote.take();
                }else if cmd["refresh"]==true || cmd["import"].is_string(){
                    let refreshing=cmd["refresh"]==true;
                    let mut site=match if refreshing { Source::saved(&current) } else { Source::parse(cmd["import"].as_str().unwrap()) } {
                        Ok(src)=>src,
                        Err(e)=>{message(&panel,&e.to_string(),false);return;}
                    };
                    site.referring_page=Source::article_url(&cmd["articleUrl"]);
                    let id=site.id.clone();
                    let request=if refreshing {Request::Refresh}else{Request::Link(site.index)};
                    remote_window.set_visible(false);
                    offered=None;
                    seq+=1; let ticket=seq;
                    remote.take();
                    pending=None;
                    if cmd["online"]!=true && !refreshing && !site.article {
                            if let Some((b,saved))=shelf::open(&home,&id) {
                                if let Ok(index)=site.resolve(&b) {
                                  if Source::saved(&b).is_ok_and(|s|s.label==site.label) && index.is_none_or(|i|i<b["variants"].as_array().unwrap().len()){
                                    guide_import::preview(&panel,ticket,&b,index.or(Some(saved)),true,false);
                                    offered=Some((b,true));
                                    return;
                                  }
                                }
                            }
                    }
                    let view=source_view(&mut context,&remote_window,proxy.clone(),ticket,&site);
                    match view{Ok(view)=>{remote=Some(view);pending=Some(Pending{ticket,id,request,started:Instant::now()});message(&panel,&format!("正在连接 {}，读取公开构筑…",site.label),true);origin=Some(site);},
                        Err(e)=>{pending=None;build_error(&mut diagnostics,&panel,e);}}
                }else if cmd["offer_ticket"].as_u64()==Some(seq){
                    if let Some((b,cached))=offered.as_ref(){
                        if let Some(i)=cmd["choose_index"].as_u64().and_then(|n|usize::try_from(n).ok()) {
                            if b["variants"].get(i).is_none(){return;}
                            if cmd["save_update"]==true && !cached && b["bd"]!=current["bd"] {
                                if let Err(e)=guide_import::save_update(&home,b,i) {
                                    ui(&panel,&format!("offerError({})",json!(e.to_string())));return;
                                }
                                show_shelf(&panel,&home,None);
                                ui(&panel,&format!("updateBadge({},false);importDone('已保存到攻略库，当前配装保持不变')",b["bd"]));
                            }else if cmd["favorite_only"]==true {
                                match guide_import::favorite(&home,b,i,*cached) {
                                    Ok(note)=>{show_shelf(&panel,&home,None);ui(&panel,&format!("importDone({})",json!(note)));},
                                    Err(e)=>{ui(&panel,&format!("offerError({})",json!(e.to_string())));return;}
                                }
                            }else if *cached && current==*b && engine.saved_variant==Some(i) {
                                ui(&panel,"importDone('当前已在使用这套方案')");
                            }else{
                                match engine.select(b,i,true) {
                                    Ok(())=>{
                                        last_text.clear();
                                        if !cached {ui(&panel,&format!("updateBadge({},false)",b["bd"]));}
                                        show(&panel,&engine,b,i,*cached);current=b.clone();
                                    },
                                    Err(e)=>{ui(&panel,&format!("offerError({})",json!(e.to_string())));return;}
                                }
                            }
                        }else{ui(&panel,"dismissOffer()");}
                        offered=None;
                    }
                }else if let (Some(name),Some(checked),Some(bd))=(cmd["core_affix"].as_str(),cmd["checked"].as_bool(),current["bd"].as_str()) {
                    if cmd["bd"] != bd {return;}
                    let mut keys:Vec<String>=serde_json::from_value(current["coreAffixes"].clone()).unwrap_or_default();
                    keys.retain(|key|key!=name);
                    if checked {keys.push(name.to_owned());}
                    let mut updated=current.clone();
                    updated["coreAffixes"]=json!(keys);
                    let i=engine.saved_variant.unwrap_or(0);
                    let path=shelf::core_path(&home,bd);
                    match engine.select(&updated,i,false) {
                        Ok(())=>{
                            current=updated;
                            if let Err(e)=path.and_then(|p|atomic(&p,&json!(keys))){build_error(&mut diagnostics,&panel,e);}
                        }
                        Err(e)=>build_error(&mut diagnostics,&panel,e),
                    }
                    ui(&panel,&format!("coreUpdated({}, {});cacheTargetCards({})",current["bd"],current.get("coreAffixes").cloned().unwrap_or(json!([])),engine.revision));
                }else if let Some(i)=cmd["variant"].as_u64(){
                    match engine.select(&current,i as usize,false){
                        Ok(())=>{last_text.clear();ui(&panel,&format!("selected({i}); connecting();cacheTargetCards({})",engine.revision));},
                        Err(e)=>{
                            diagnostics.record(Level::Error,"desktop_build_sync_failed",&e);
                            ui(&panel,&format!("stopped({})",json!(e.to_string())));
                        }
                    }
                }
            }
            Event::UserEvent(Action::Verification(ticket))=>{
                if pending.as_ref().is_some_and(|p|p.ticket==ticket){
                    if let Some(site)=&origin{
                        remote_window.set_title(&format!("网站验证 · {}",site.load.host_str().unwrap()));
                        remote_window.set_visible(true);
                        message(&panel,"请在网站窗口完成验证，验证后将继续读取。",true);
                    }
                }
            }
            Event::UserEvent(Action::ImportProgress(ticket, text))=>{
                if pending.as_ref().is_some_and(|p|p.ticket==ticket) {
                    remote_window.set_visible(false);
                    message(&panel,text,true);
                }
            }
            Event::UserEvent(Action::Import(ticket,raw))=>{
                let Some(Pending{id,request,..})=Pending::response(&mut pending,ticket) else{return;};
                let Some(site)=origin.take() else{return;};
                remote_window.set_visible(false);
                remote.take();
                let result=(||->Result<()> {
                    if site.article {
                        let response:Value=serde_json::from_str(&raw)?;
                        if let Some(e)=response["error"].as_str(){return Err(e.to_owned().into());}
                        let links:Vec<_>=response["links"].as_array().ok_or("文章内没有构筑")?.iter()
                            .filter_map(Value::as_str).filter(|s|s.starts_with("https://") && Source::parse(s).is_ok_and(|p|!p.article)).take(32).collect();
                        if links.is_empty(){return Err("文章内没有可识别的构筑".into())}
                        ui(&panel,&format!("articleLinks({},{})",json!(links),json!(site.page.as_str())));
                        return Ok(());
                    }
                    let mut b=build_cache::imported(&home,&id,&raw)?;
                    let saved=Source::saved(&b)?;
                    if saved.label!=site.label || saved.page!=site.page {return Err("来源核对失败".into())}
                    let index=site.resolve(&b)?.or(request.resolve(&b,&current,engine.saved_variant.unwrap_or(0))?);
                    let old=if current["bd"]==id {
                        Some((current.clone(),engine.saved_variant.unwrap_or(0)))
                    }else{shelf::open(&home,&id)};
                    let article=site.referring_page.or_else(||old.as_ref().and_then(|(prev,_)|Source::article_url(&prev["source"]["articleUrl"])));
                    if let Some(url)=article { b["source"]["articleUrl"]=json!(url.as_str()); }
                    if let Some((previous,j))=old {
                        let same=shelf::same_content(&previous,&b) && previous["source"]["articleUrl"]==b["source"]["articleUrl"];
                        ui(&panel,&format!("updateBadge({},{})",json!(id),!same));
                        if same && site.variant.is_none() && (matches!(request,Request::Refresh)||matches!(request,Request::Link(None))){
                            ui(&panel,"importDone('已检查，攻略内容没有变化')");
                            return Ok(());
                        }
                        let selected=index.or_else(||guide_import::match_plan(&previous,j,&b));
                        ui(&panel,&format!("previewGuide({ticket},{b},{},false,{},{previous},{j})",json!(selected),!same));
                    }else{
                        guide_import::preview(&panel,ticket,&b,index,false,false);
                    }
                    offered=Some((b,false));
                    Ok(())
                })();
                if let Err(e)=result{build_error(&mut diagnostics,&panel,e);}
            }
            Event::MainEventsCleared if Instant::now()>=next_status=>{
                next_status=Instant::now()+Duration::from_millis(400);
                removed.retain(|(id,at)|{
                    if at.elapsed()<Duration::from_secs(12){return true;}
                    let _=shelf::purge_removed(&home,id);
                    false
                });
                if let Some(b)=browser.as_mut(){b.refresh();}
                if let Some(note)=characters.poll_session(&engine.session) {
                    ui(&panel,&format!("advisorState({})",characters.ui_state()));
                    let diag = gear_diagnostics::evaluate_character(characters.active_profile(), (!current.is_null()).then_some(&current), engine.saved_variant.unwrap_or(0));
                    ui(&panel,&format!("advisorDiagnostics({})",json!(&diag)));
                    ui(&panel,&format!("advisorToast({})",json!(note)));
                }
                if let Some(candidate)=characters.take_pending_compare() {
                    if let Some(equipped)=characters.active_profile().slots.get(&candidate.slot_key) {
                        let verdict = gear_diagnostics::compare_items(
                            equipped,
                            &candidate,
                            (!current.is_null()).then_some(&current),
                            engine.saved_variant.unwrap_or(0),
                            &characters.active_profile().class_name,
                        );
                        ui(&panel,&format!("advisorCompare({})",json!(&verdict)));
                    }
                }
                boss.tick(&panel);
                if let Some(e)=engine.start_error.take() {
                    diagnostics.record(Level::Error,"desktop_overlay_start_failed",&e);
                    ui(&panel,&format!("stopped({})",json!(format!("识别引擎启动失败（{e}）"))));
                }
                if let Some(e)=engine.cache_error.take() {
                    diagnostics.record(Level::Error,"desktop_variant_save_failed",&e);
                    message(&panel,"配装已生效，但未能保存到本机。请检查存储空间和写入权限。",false);
                }
                if pending.as_ref().is_some_and(|v|v.started.elapsed()>Duration::from_secs(if remote_window.is_visible(){150}else{50})){
                    remote_window.set_visible(false);
                    pending=None;remote.take();
                    diagnostics.record(Level::Warn,"desktop_import_timeout","Build import timed out");
                    message(&panel,"读取超时，请检查网络和配装公开状态后重试。",false);
                }
                if let Ok(Some(exit))=engine.child.as_mut().map_or(Ok(None),|c|c.try_wait()){
                    engine.child=None;
                    heroes=hero_guides::Memory::default();
                    diagnostics.record(Level::Warn,"desktop_overlay_stopped",exit);
                    ui(&panel,&format!("stopped({})",json!(format!("识别引擎已退出（{exit}）"))));
                }
                if engine.child.is_none(){return;}
                if let Some(s)=fs::read(engine.session.join("status.json")).ok().and_then(|b|serde_json::from_slice::<Value>(&b).ok()).filter(|s|s["revision"]==engine.revision && s["bd"]==current["bd"]){
                    if let Some(i)=s["variant"].as_u64().map(|n|n as usize) {
                        if s["error"].is_null() && current["variants"].get(i).is_some() && engine.saved_variant!=Some(i) {
                            // Also persist variants chosen by the overlay hotkey or tray.
                            engine.remember(&current,i);
                        }
                    }
                    match heroes.update(&home,&s,&current,pending.is_some() || offered.is_some() || updating){
                        Ok(Some((b,i)))=>match engine.select(&b,i,true){
                            Ok(())=>{last_text.clear();show(&panel,&engine,&b,i,true);current=b;return;},
                            Err(e)=>build_error(&mut diagnostics,&panel,e),
                        },
                        Err(_)=>ui(&panel,"heroNotice('角色攻略记录不可用，请选择完整攻略后重新关联。')"),
                        Ok(None)=>{},
                    }
                    let js=format!("runtime({s})");
                    if js!=last_text{ui(&panel,&js);last_text=js;}
                }
            }
            _=>{}
        }
    })
}
fn main() {
    if let Err(e) = run() {
        let msg: Vec<u16> = format!("HongHUD 启动失败\n{e}\0")
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "HongHUD · 洪哥暗黑4助手\0".encode_utf16().collect();
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, flags: u32) -> i32;
        }
        unsafe {
            MessageBoxW(0, msg.as_ptr(), title.as_ptr(), 16);
        }
    }
}

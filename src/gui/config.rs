//! The MCRender page (accounts and assets) and the first-launch account
//! chooser.
//!
//! Reached from Options, next to Credits & Attribution. It uses the same
//! tabbed page chrome as Create New World and Video Settings: a `MenuTabBar`
//! flush against the top of the screen, the section under it and a footer with
//! Done.
//!
//! The Accounts tab is laid out like the resource pack list: 36 px rows, a
//! 32 px icon, and the icon itself carries the three buttons (play, move up,
//! move down), with a Delete button on the row. Add Account opens the same
//! offline-or-Microsoft flow the first launch shows, so both places are one
//! piece of UI.

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use crate::accounts::{self, Account, Accounts, AuthEvent};
use crate::assets::download::{self, Progress};
use crate::assets::{Assets, Texture};
use crate::gfx::{Filter, Frame, Painter, PanoramaFaces};
use crate::gui::menu::{self, Action};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{Hit, Widgets};
use crate::gui::{Rect, Ui};

const WHITE: u32 = 0xFFFF_FFFF;
const TEXT: u32 = 0xFFE0_E0E0;
const MUTED: u32 = 0xFFA0_A0A0;
const ERROR: u32 = 0xFFFF_5555;
const LINK: u32 = 0xFFAA_AAFF;
const CODE: u32 = 0xFFFF_FF55;
const ACTIVE: u32 = 0xFF55_FF55;
const FIELD: u32 = 0xFF00_0000;
const FIELD_BORDER: u32 = 0xFFA0_A0A0;
const PLACEHOLDER: u32 = 0xFF70_7070;

const DONE_ID: u32 = 90;
const ADD_ID: u32 = 60;
const REDOWNLOAD_ID: u32 = 62;
const OPEN_BROWSER_ID: u32 = 63;
const BACK_ID: u32 = 64;
const OFFLINE_ID: u32 = 65;
const MICROSOFT_ID: u32 = 66;
const CREATE_ID: u32 = 67;
const TAB_BASE: u32 = 300;
/// One Delete button per row, numbered from here.
const DELETE_BASE: u32 = 1000;

const LIST_TOP: i32 = 64;
const SUB_TITLE_Y: i32 = 20;

// Account rows follow `PackSelectionScreen`'s list: a 36 px slot with a 32 px
// icon, and a 13 px gap reserved above the rows for a message.
const LIST_WIDTH: i32 = 220;
const LIST_BOTTOM_GAP: i32 = 56;
const ROW_HEIGHT: i32 = 36;
const ICON: i32 = 32;
const DELETE_W: i32 = 48;
const SCROLLBAR: i32 = 6;
const SCROLL_STEP: i32 = 18;
const ERROR_LINE: i32 = 10;
/// Dark wash over the icon while its three buttons are shown, so the light
/// glyphs stay readable on top of the account logo.
const ICON_WASH: u32 = 0xC000_0000;
/// The wash a selection list puts over the panorama behind its rows.
const LIST_BACKGROUND: u32 = 0x8C00_0000;

const FIELD_W: i32 = 200;
const FIELD_Y: i32 = 90;

/// The sign-in page is Microsoft's, and it names the application behind the
/// client id. This build uses the shared public Minecraft client id, which
/// belongs to Prism Launcher, so the page says "Prism Launcher" unless the
/// player runs their own Azure application.
const APP_NOTE: &str = "Microsoft lists this app as \"Prism Launcher\".";

pub const TABS: [&str; 2] = ["Accounts", "Assets"];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// The account list (MCRender page only).
    #[default]
    List,
    /// Offline or Microsoft?
    Choose,
    /// Entering a username for an offline account.
    Offline,
    /// The device-code panel while a sign-in or renewal runs.
    Microsoft,
}

/// The three buttons drawn over an account's icon, like the pack list's
/// select/move-up/move-down quadrants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowPart {
    /// Activate the account (the pack list's "select" sprite).
    Play,
    Up,
    Down,
}

/// The username field. Input is filtered as it is typed, so the only invalid
/// states are "empty" and "too short"; the field cannot grow past the 16
/// character limit.
#[derive(Default, Clone)]
pub struct TextInput {
    pub text: String,
}

impl TextInput {
    pub fn push(&mut self, ch: char) {
        if self.text.chars().count() >= accounts::OFFLINE_NAME_MAX {
            return;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' {
            self.text.push(ch);
        }
    }

    pub fn backspace(&mut self) {
        self.text.pop();
    }

    pub fn clear(&mut self) {
        self.text.clear();
    }

    /// Why the current text cannot be submitted, or `None` when it can. An
    /// empty field is not an error, it simply is not ready yet.
    pub fn error(&self) -> Option<&'static str> {
        if self.text.trim().is_empty() {
            None
        } else {
            accounts::offline_name_error(self.text.trim())
        }
    }

    pub fn ready(&self) -> bool {
        accounts::offline_name_error(self.text.trim()).is_none()
    }
}

pub struct Auth {
    pub rx: Receiver<AuthEvent>,
    pub url: Option<String>,
    pub code: Option<String>,
    pub error: Option<String>,
    /// True when an existing account is being renewed rather than a new one
    /// being signed in.
    pub renewing: bool,
}

pub struct DownloadState {
    pub rx: Receiver<Progress>,
    pub progress: Progress,
}

#[derive(Default)]
pub struct State {
    pub tab: usize,
    /// List, chooser or one of the account forms.
    pub mode: Mode,
    pub username: TextInput,
    /// First row shown in the account list, in list pixels.
    pub scroll: i32,
    pub auth: Option<Auth>,
    pub download: Option<DownloadState>,
    /// Failure of the last account or asset operation on this page.
    pub last_error: Option<String>,
    /// Set once the session's accounts were offered a silent token refresh.
    refreshed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Connecting,
    Code,
    Error,
}

/// Which part of the sign-in panel to draw. An error always wins: a failed
/// poll must not keep looking like it is still waiting, which is how a
/// sign-in could sit on "Waiting for Microsoft..." forever after the code was
/// shown.
pub fn stage(auth: &Auth) -> Stage {
    if auth.error.is_some() {
        Stage::Error
    } else if auth.code.is_some() {
        Stage::Code
    } else {
        Stage::Connecting
    }
}

/// What a Play click has to do to the session behind an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    /// An offline account holds no token and is ready as it is.
    Ready,
    /// A Microsoft account that kept its refresh token: renew both tokens.
    Renew,
    /// Nothing was stored to renew with, so only a sign-in can help.
    SignIn,
}

/// How Play renews an account's session. The Microsoft refresh token outlives
/// the Minecraft token by weeks, so renewing it is enough to play again; the
/// device-code sign-in is only the fallback for an account that was stored
/// without one (or whose token Microsoft has revoked, which then reports the
/// failure and can be re-added).
pub fn play_session(account: &Account) -> Session {
    if account.is_offline() {
        Session::Ready
    } else if account.msa_refresh.is_empty() {
        Session::SignIn
    } else {
        Session::Renew
    }
}

impl State {
    fn begin(&mut self, rx: Receiver<AuthEvent>, renewing: bool) {
        self.auth = Some(Auth {
            rx,
            url: None,
            code: None,
            error: None,
            renewing,
        });
    }

    /// Start a device-code sign-in and show its panel. An older worker (a
    /// background renewal, or a previous code) is dropped.
    pub fn start_login(&mut self) {
        self.last_error = None;
        self.mode = Mode::Microsoft;
        self.begin(crate::accounts::begin_login(), false);
    }

    /// Renew an account's Microsoft and Minecraft tokens with the refresh token
    /// it was signed in with, showing the same panel as a sign-in.
    pub fn start_renew(&mut self, account: Account) {
        self.last_error = None;
        self.mode = Mode::Microsoft;
        self.begin(crate::accounts::begin_refresh(account), true);
    }

    /// Renew expired tokens in the background once per session. This is a
    /// no-op while offline or when nothing is expired, and it never switches
    /// the page away from the account list.
    pub fn refresh_expired(&mut self, accounts: &Accounts) {
        if self.refreshed {
            return;
        }
        self.refreshed = true;
        if self.auth.is_some() {
            return;
        }
        let Some(account) = accounts
            .list
            .iter()
            .find(|account| account.expired() && !account.msa_refresh.is_empty())
            .cloned()
        else {
            return;
        };
        self.begin(crate::accounts::begin_refresh(account), true);
    }

    /// Take account events from the sign-in/refresh worker. Returns true when
    /// the store changed and has to be written to disk.
    pub fn poll_auth(&mut self, root: &Path, accounts: &mut Accounts) -> bool {
        let Some(auth) = self.auth.as_mut() else {
            return false;
        };
        let mut changed = false;
        let mut finished = false;
        loop {
            match auth.rx.try_recv() {
                Ok(AuthEvent::Code { url, code }) => {
                    auth.url = Some(url);
                    auth.code = Some(code);
                }
                Ok(AuthEvent::Logged(account)) => {
                    accounts.insert(*account);
                    changed = true;
                    finished = true;
                }
                Ok(AuthEvent::Refreshed(account)) => {
                    if let Some(index) = accounts
                        .list
                        .iter()
                        .position(|entry| entry.uuid == account.uuid)
                    {
                        accounts.list[index] = *account;
                        changed = true;
                    }
                    finished = true;
                }
                Ok(AuthEvent::Failed(err)) => {
                    auth.error = Some(err);
                    // Keep the panel open so the message can be read; Back
                    // closes it.
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if auth.error.is_none() {
                        auth.error = Some("the sign-in worker stopped unexpectedly".to_owned());
                    }
                    break;
                }
            }
        }
        if changed {
            if let Err(err) = accounts.save(root) {
                eprintln!("[accounts] {err}");
            }
        }
        if finished {
            self.auth = None;
            self.mode = Mode::List;
            self.refreshed = true;
        } else if self.mode != Mode::Microsoft {
            // A silent renewal failed while the account list is what is
            // visible: report it on the page instead of latching an error
            // behind a panel nobody opened.
            if let Some(error) = self.auth.as_ref().and_then(|auth| auth.error.clone()) {
                self.last_error = Some(format!("Account session: {error}"));
                self.auth = None;
            }
        }
        changed
    }

    pub fn start_download(&mut self, root: &Path, force: bool) {
        if self.download.is_some() {
            return;
        }
        self.last_error = None;
        self.download = Some(DownloadState {
            rx: download::start(root.to_path_buf(), force),
            progress: Progress::default(),
        });
    }

    /// Read queued download samples. Returns true once the download ended
    /// (successfully or not), so the caller can reload or report.
    pub fn poll_download(&mut self) -> Option<Progress> {
        let state = self.download.as_mut()?;
        loop {
            match state.rx.try_recv() {
                Ok(progress) => {
                    state.progress = progress;
                    if state.progress.finished || state.progress.failed.is_some() {
                        let ended = state.progress.clone();
                        self.download = None;
                        return Some(ended);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let mut progress = state.progress.clone();
                    if progress.failed.is_none() {
                        progress.failed = Some("the asset download stopped unexpectedly".to_owned());
                    }
                    self.download = None;
                    return Some(progress);
                }
            }
        }
    }

    pub fn downloading(&self) -> bool {
        self.download.is_some()
    }
}

/// `899b3d9184be320c9040582350f5243e` -> `899b3d91-84be-320c-9040-582350f5243e`.
fn dashed(uuid: &str) -> String {
    if uuid.len() != 32 {
        return uuid.to_owned();
    }
    format!(
        "{}-{}-{}-{}-{}",
        &uuid[0..8],
        &uuid[8..12],
        &uuid[12..16],
        &uuid[16..20],
        &uuid[20..32]
    )
}

/// The first-launch screen has no list behind it, so an unset mode is the
/// chooser rather than the (empty) list.
fn chooser_mode(state: &State) -> Mode {
    match state.mode {
        Mode::List => Mode::Choose,
        other => other,
    }
}

fn add_tabs(ui: Ui, state: &State, widgets: &mut Widgets) {
    // The tab row sits flush against the top of the screen, where the Create
    // New World tabs are, instead of under a page title.
    for (index, label) in TABS.iter().enumerate() {
        widgets.tab(
            menu::tab_rect(ui, index, TABS.len(), 0),
            *label,
            TAB_BASE + index as u32,
            index == state.tab,
        );
    }
}

/// The list sits below the tabs; a page-level error message takes a line of
/// its space so the rows never cover it.
fn list_top(state: &State) -> i32 {
    if state.last_error.is_some() {
        LIST_TOP + 2 * ERROR_LINE
    } else {
        LIST_TOP
    }
}

fn list_rect(ui: Ui, state: &State) -> Rect {
    let top = list_top(state);
    Rect::new(
        ui.width / 2 - LIST_WIDTH / 2,
        top,
        LIST_WIDTH,
        (ui.height - LIST_BOTTOM_GAP - top).max(0),
    )
}

fn row_top(index: usize, scroll: i32) -> i32 {
    // Four pixels above the first icon, like `AbstractSelectionList`'s `y0 + 4`.
    LIST_TOP + 4 + index as i32 * ROW_HEIGHT - scroll
}

fn delete_rect(list: Rect, y: i32) -> Rect {
    Rect::new(list.x + list.w - DELETE_W - 4, y + 6, DELETE_W, 20)
}

fn max_scroll(ui: Ui, accounts: &Accounts, state: &State) -> i32 {
    (4 + accounts.list.len() as i32 * ROW_HEIGHT - list_rect(ui, state).h).max(0)
}

/// Which of the three buttons over the icon the pointer is on. The split is
/// the pack screen's: the icon's left half is the main button, the right half
/// moves the row up or down, and the seam between the chevrons is the row's
/// own action, exactly as `PackEntry.mouseClicked` reads it.
fn icon_part(icon: Rect, mouse: (i32, i32)) -> Option<RowPart> {
    if !icon.contains(mouse.0, mouse.1) {
        return None;
    }
    let rel_x = mouse.0 - icon.x;
    let rel_y = mouse.1 - icon.y;
    if rel_x < 16 || rel_y == 16 {
        Some(RowPart::Play)
    } else if rel_y < 16 {
        Some(RowPart::Up)
    } else {
        Some(RowPart::Down)
    }
}

/// The row and icon button under the pointer.
fn account_row_at(
    ui: Ui,
    accounts: &Accounts,
    state: &State,
    mouse: (i32, i32),
) -> Option<(usize, RowPart)> {
    let list = list_rect(ui, state);
    if !list.contains(mouse.0, mouse.1) || mouse.0 >= list.x + list.w - SCROLLBAR {
        return None;
    }
    for index in 0..accounts.list.len() {
        let y = row_top(index, state.scroll);
        if mouse.1 >= y && mouse.1 < y + ROW_HEIGHT {
            return icon_part(Rect::new(list.x + 2, y + 2, ICON, ICON), mouse)
                .map(|part| (index, part));
        }
    }
    None
}

/// The hand cursor over a row's icon buttons.
pub fn row_under_pointer(ui: Ui, accounts: &Accounts, state: &State, mouse: (i32, i32)) -> bool {
    account_row_at(ui, accounts, state, mouse).is_some()
}

pub fn scroll_accounts(ui: Ui, accounts: &Accounts, state: &mut State, direction: f32) {
    let max = max_scroll(ui, accounts, state);
    let step = direction.signum() as i32 * SCROLL_STEP;
    state.scroll = (state.scroll - step).clamp(0, max);
}

/// Keep the offset valid after an account was added or deleted.
pub fn clamp_scroll(ui: Ui, accounts: &Accounts, state: &mut State) {
    state.scroll = state.scroll.clamp(0, max_scroll(ui, accounts, state));
}

/// Buttons of the account list and its footer. The icon's three buttons are
/// sprites, hit-tested like the pack screen's, so only Delete and Add are
/// regular widgets here.
fn account_list_widgets(ui: Ui, accounts: &Accounts, state: &State, widgets: &mut Widgets) {
    let list = list_rect(ui, state);
    for index in 0..accounts.list.len() {
        let y = row_top(index, state.scroll);
        // A row that is only partly inside the list gets no Delete button, or
        // the button would float outside the list's clipping rectangle.
        if y < list.y || y + ROW_HEIGHT > list.y + list.h {
            continue;
        }
        widgets.button(delete_rect(list, y), "Delete", DELETE_BASE + index as u32);
    }
    widgets.button(
        Rect::new(ui.width / 2 - 100, ui.height - 52, 200, 20),
        "Add Account",
        ADD_ID,
    );
}

/// Footer buttons of the chooser and of the two account forms.
fn chooser_widgets(ui: Ui, state: &State, widgets: &mut Widgets) {
    let center = ui.width / 2;
    match chooser_mode(state) {
        Mode::Choose => {
            widgets.button(
                Rect::new(center - 100, 110, 200, 20),
                "Play Offline",
                OFFLINE_ID,
            );
            widgets.button(
                Rect::new(center - 100, 134, 200, 20),
                "Sign in with Microsoft",
                MICROSOFT_ID,
            );
        }
        Mode::Offline => {
            if state.username.ready() {
                widgets.button(
                    Rect::new(center - 155, ui.height - 52, 150, 20),
                    "Create Account",
                    CREATE_ID,
                );
            } else {
                widgets.disabled_button(
                    Rect::new(center - 155, ui.height - 52, 150, 20),
                    "Create Account",
                    CREATE_ID,
                );
            }
            widgets.button(
                Rect::new(center + 5, ui.height - 52, 150, 20),
                "Back",
                BACK_ID,
            );
        }
        _ => match state.auth.as_ref().map(stage) {
            Some(Stage::Code) => {
                widgets.button(
                    Rect::new(center - 155, ui.height - 52, 150, 20),
                    "Open Browser",
                    OPEN_BROWSER_ID,
                );
                widgets.button(
                    Rect::new(center + 5, ui.height - 52, 150, 20),
                    "Cancel",
                    BACK_ID,
                );
            }
            _ => {
                widgets.button(
                    Rect::new(center - 100, ui.height - 52, 200, 20),
                    "Back",
                    BACK_ID,
                );
            }
        },
    }
}

pub fn widgets(ui: Ui, accounts: &Accounts, state: &State, installed: bool) -> Widgets {
    let mut widgets = Widgets::new();
    add_tabs(ui, state, &mut widgets);
    match state.tab {
        0 => match state.mode {
            Mode::List => account_list_widgets(ui, accounts, state, &mut widgets),
            _ => {
                chooser_widgets(ui, state, &mut widgets);
                // The chooser itself is reached from the list, so it needs a
                // way back that the first-launch screen (which has Skip) does
                // not.
                if chooser_mode(state) == Mode::Choose {
                    widgets.button(
                        Rect::new(ui.width / 2 - 155, ui.height - 52, 150, 20),
                        "Back",
                        BACK_ID,
                    );
                }
            }
        },
        _ => {
            widgets.button(
                Rect::new(ui.width / 2 - 75, 124, 150, 20),
                if state.downloading() {
                    "Downloading Assets..."
                } else if installed {
                    "Re-download Assets"
                } else {
                    "Download Assets"
                },
                REDOWNLOAD_ID,
            );
        }
    }
    widgets.button(
        Rect::new(ui.width / 2 - 75, ui.height - 28, 150, 20),
        "Done",
        DONE_ID,
    );
    widgets
}

/// The first-launch screen has no way past it: a player without an offline
/// account or a Microsoft sign-in has no identity to play with.
pub fn first_run_widgets(ui: Ui, state: &State) -> Widgets {
    let mut widgets = Widgets::new();
    chooser_widgets(ui, state, &mut widgets);
    widgets
}

pub fn render(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    accounts: &Accounts,
    state: &State,
    installed: bool,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    menu::draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        fov_degrees,
        background,
        blur,
    );
    let widgets = widgets(ui, accounts, state, installed);
    // Same chrome as Create New World and Video Settings: the tab row names the
    // page, so there is no separate title above it.
    if let Some(bar) = menu::tab_bar_of(&widgets, TAB_BASE, TABS.len()) {
        menu::draw_tabbed_page_chrome(&mut painter, assets, ui, bar);
    } else {
        menu::draw_submenu_chrome(&mut painter, assets, ui);
    }

    match state.tab {
        0 => match state.mode {
            Mode::List => render_account_list(&mut painter, assets, ui, accounts, state, mouse),
            _ => render_chooser(&mut painter, assets, ui, state),
        },
        _ => render_assets(&mut painter, assets, ui, state, installed),
    }

    widgets.render(&mut painter, assets, mouse, focused);
}

/// First launch: no assets boot screen any more, but no account either.
pub fn render_first_run(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &State,
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    focused: Option<u32>,
) {
    let mut painter = Painter::new(frame);
    menu::draw_background(
        &mut painter,
        assets,
        ui,
        panorama,
        fov_degrees,
        background,
        blur,
    );
    menu::draw_submenu_chrome(&mut painter, assets, ui);
    assets.font.draw_centered(
        &mut painter,
        "Welcome",
        ui.width / 2,
        SUB_TITLE_Y,
        WHITE,
        true,
    );
    render_chooser(&mut painter, assets, ui, state);
    first_run_widgets(ui, state).render(&mut painter, assets, mouse, focused);
}

fn render_account_list(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    accounts: &Accounts,
    state: &State,
    mouse: (i32, i32),
) {
    let center = ui.width / 2;
    let list = list_rect(ui, state);
    if list.w > 0 && list.h > 0 {
        painter.fill(&assets.white, list, LIST_BACKGROUND);
    }

    if let Some(error) = &state.last_error {
        let mut y = LIST_TOP - 6;
        for line in assets.font.wrap(error, ui.width - 40).iter().take(2) {
            assets.font.draw_centered(painter, line, center, y, ERROR, true);
            y += ERROR_LINE;
        }
    }

    if accounts.list.is_empty() {
        assets.font.draw_centered(
            painter,
            "No accounts",
            center,
            list_top(state) + 12,
            WHITE,
            true,
        );
        let lines = [
            "Add an offline account, or sign in with Microsoft.",
            "The active account is the one a launch would use.",
        ];
        for (line, text) in lines.iter().enumerate() {
            assets.font.draw_centered(
                painter,
                text,
                center,
                list_top(state) + 34 + line as i32 * 12,
                MUTED,
                true,
            );
        }
        return;
    }

    painter.push_clip(list);
    for index in 0..accounts.list.len() {
        let y = row_top(index, state.scroll);
        if y + ROW_HEIGHT < list.y || y > list.y + list.h {
            continue;
        }
        draw_account_row(painter, assets, list, accounts, index, y, mouse);
    }
    painter.pop_clip();
    draw_scrollbar(painter, assets, ui, accounts, state, mouse);
}

/// One row: icon, name, account kind, the active marker and the Delete button
/// the widget layer draws for it.
fn draw_account_row(
    painter: &mut Painter,
    assets: &Assets,
    list: Rect,
    accounts: &Accounts,
    index: usize,
    y: i32,
    mouse: (i32, i32),
) {
    let Some(account) = accounts.list.get(index) else {
        return;
    };
    let active = accounts.active == Some(index);
    let icon = Rect::new(list.x + 2, y + 2, ICON, ICON);
    draw_account_icon(painter, assets, icon, account.is_offline());

    let text_x = icon.x + ICON + 6;
    assets
        .font
        .draw(painter, &account.name, text_x, y + 4, WHITE, true);
    let kind = if account.is_offline() {
        "Offline account"
    } else {
        "Microsoft account"
    };
    assets.font.draw(painter, kind, text_x, y + 15, MUTED, true);

    if active {
        // A green bar on the row's edge and a label, so the active account is
        // visible without reading the smaller text.
        painter.fill(
            &assets.white,
            Rect::new(list.x, y + 2, 2, ICON),
            ACTIVE,
        );
        let label = "active";
        let width = assets.font.width(label);
        let delete = delete_rect(list, y);
        assets
            .font
            .draw(painter, label, delete.x - width - 6, y + 15, ACTIVE, true);
    }

    // Like `PackEntry`, the three buttons only appear while the pointer is on
    // the icon; the wash keeps them readable over the sprite.
    if let Some(part) = icon_part(icon, mouse) {
        painter.fill(&assets.white, icon, ICON_WASH);
        draw_icon_buttons(painter, assets, icon, part);
    }
}

/// The Microsoft logo (four squares) for an account that signs in with
/// Microsoft, and the same logo greyed out with a red slash for an offline
/// account, which has no Microsoft identity at all.
fn draw_account_icon(painter: &mut Painter, assets: &Assets, icon: Rect, offline: bool) {
    painter.fill(&assets.white, icon, 0xFF1A_1A1A);
    let size = 10;
    let gap = 2;
    let span = size * 2 + gap;
    let left = icon.x + (ICON - span) / 2;
    let top = icon.y + (ICON - span) / 2;
    let squares = if offline {
        [0xFF6E_6E6E; 4]
    } else {
        // Microsoft's red, green, blue and yellow.
        [0xFFF2_5022, 0xFF7F_BA00, 0xFF00_A4EF, 0xFFFF_B900]
    };
    for (index, color) in squares.iter().enumerate() {
        let dx = (index as i32 % 2) * (size + gap);
        let dy = (index as i32 / 2) * (size + gap);
        painter.fill(
            &assets.white,
            Rect::new(left + dx, top + dy, size, size),
            *color,
        );
    }
    if offline {
        // A red line through the logo: this account is not a Microsoft one.
        for step in 0..(ICON - 9) {
            painter.fill(
                &assets.white,
                Rect::new(icon.x + 3 + step, icon.y + 3 + step, 3, 3),
                0xFFFF_3B30,
            );
        }
    }
}

/// The `transferable_list` cell each account icon button draws, whole over its
/// 32 px icon, so both lists put the buttons on exactly the same pixels.
/// `move_up` / `move_down` shift the row, and `select` is the arrow that points
/// into the list: the account list is the "selected" side, but its main button
/// plays the account, where the selected pack row shows the `unselect` arrow.
/// Nothing else about the three buttons changes on hover.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PackCell {
    Select,
    SelectHighlighted,
    MoveUp,
    MoveUpHighlighted,
    MoveDown,
    MoveDownHighlighted,
}

impl PackCell {
    fn texture<'a>(self, assets: &'a Assets) -> &'a Arc<Texture> {
        let icons = &assets.pack_icons;
        match self {
            Self::Select => &icons.select,
            Self::SelectHighlighted => &icons.select_highlighted,
            Self::MoveUp => &icons.move_up,
            Self::MoveUpHighlighted => &icons.move_up_highlighted,
            Self::MoveDown => &icons.move_down,
            Self::MoveDownHighlighted => &icons.move_down_highlighted,
        }
    }
}

fn icon_button_cell(part: RowPart, hovered: bool) -> PackCell {
    match (part, hovered) {
        (RowPart::Play, false) => PackCell::Select,
        (RowPart::Play, true) => PackCell::SelectHighlighted,
        (RowPart::Up, false) => PackCell::MoveUp,
        (RowPart::Up, true) => PackCell::MoveUpHighlighted,
        (RowPart::Down, false) => PackCell::MoveDown,
        (RowPart::Down, true) => PackCell::MoveDownHighlighted,
    }
}

fn draw_icon_buttons(painter: &mut Painter, assets: &Assets, icon: Rect, part: RowPart) {
    for control in [RowPart::Play, RowPart::Up, RowPart::Down] {
        let texture = icon_button_cell(control, control == part).texture(assets);
        painter.rect(
            texture,
            icon,
            [0.0, 0.0, texture.width as f32, texture.height as f32],
            WHITE,
            Filter::Nearest,
        );
    }
}

fn draw_scrollbar(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    accounts: &Accounts,
    state: &State,
    mouse: (i32, i32),
) {
    let list = list_rect(ui, state);
    let max = max_scroll(ui, accounts, state);
    if max <= 0 {
        return;
    }
    let track = Rect::new(list.x + list.w - SCROLLBAR, list.y, SCROLLBAR, list.h);
    painter.fill(&assets.white, track, 0xFF00_0000);
    let thumb_height = (list.h * list.h / max).clamp(32, (list.h - 8).max(32));
    let travel = (list.h - thumb_height).max(0);
    let scroll = state.scroll.clamp(0, max);
    let thumb_y = list.y + scroll * travel / max;
    let thumb = Rect::new(track.x, thumb_y, SCROLLBAR, thumb_height);
    let hovered = thumb.contains(mouse.0, mouse.1);
    painter.fill(
        &assets.white,
        thumb,
        if hovered { 0xFFC0_C0C0 } else { 0xFF80_8080 },
    );
}

#[allow(clippy::too_many_arguments)]
fn render_chooser(painter: &mut Painter, assets: &Assets, ui: Ui, state: &State) {
    let center = ui.width / 2;
    match chooser_mode(state) {
        Mode::Choose => {
            assets.font.draw_centered(
                painter,
                "Set Up an Account",
                center,
                64,
                WHITE,
                true,
            );
            let mut y = 84;
            for line in assets
                .font
                .wrap(
                    "Play offline with any username, or sign in with a Microsoft account.",
                    ui.width - 60,
                )
                .iter()
            {
                assets.font.draw_centered(painter, line, center, y, TEXT, true);
                y += 10;
            }
        }
        Mode::Offline => {
            assets
                .font
                .draw_centered(painter, "Offline Mode", center, 64, WHITE, true);
            assets.font.draw_centered(
                painter,
                "Username",
                center,
                FIELD_Y - 12,
                MUTED,
                true,
            );
            let field = Rect::new(center - FIELD_W / 2, FIELD_Y, FIELD_W, 20);
            draw_field(painter, assets, field, state);

            let mut y = FIELD_Y + 32;
            for line in assets
                .font
                .wrap(APP_NOTE_OFFLINE, ui.width - 60)
                .iter()
            {
                assets.font.draw_centered(painter, line, center, y, MUTED, true);
                y += 10;
            }
            y += 4;
            if let Some(error) = state
                .last_error
                .clone()
                .or_else(|| state.username.error().map(str::to_owned))
            {
                for line in assets.font.wrap(&error, ui.width - 60) {
                    assets.font.draw_centered(painter, &line, center, y, ERROR, true);
                    y += 10;
                }
            } else if state.username.ready() {
                let uuid = dashed(&accounts::offline_uuid(state.username.text.trim()));
                assets.font.draw_centered(
                    painter,
                    &format!("UUID {uuid}"),
                    center,
                    y,
                    MUTED,
                    true,
                );
            }
        }
        _ => render_microsoft(painter, assets, ui, state),
    }
}

const APP_NOTE_OFFLINE: &str =
    "Offline mode only changes the name and UUID; it cannot join online-mode servers. The UUID is \
     generated from the name, as offline launchers do.";

/// The typed name in a field with vanilla's black box and a caret; the caret
/// is simply drawn after the text because the field always owns the keyboard
/// while this form is open.
fn draw_field(painter: &mut Painter, assets: &Assets, rect: Rect, state: &State) {
    painter.fill(&assets.white, rect, FIELD);
    painter.fill(
        &assets.white,
        Rect::new(rect.x, rect.y, rect.w, 1),
        FIELD_BORDER,
    );
    painter.fill(
        &assets.white,
        Rect::new(rect.x, rect.y + rect.h - 1, rect.w, 1),
        FIELD_BORDER,
    );
    painter.fill(
        &assets.white,
        Rect::new(rect.x, rect.y, 1, rect.h),
        FIELD_BORDER,
    );
    painter.fill(
        &assets.white,
        Rect::new(rect.x + rect.w - 1, rect.y, 1, rect.h),
        FIELD_BORDER,
    );
    let text = state.username.text.as_str();
    if text.is_empty() {
        assets.font.draw(
            painter,
            "Steve",
            rect.x + 5,
            rect.y + 6,
            PLACEHOLDER,
            false,
        );
    } else {
        assets.font.draw(painter, text, rect.x + 5, rect.y + 6, WHITE, false);
    }
    let caret = rect.x + 5 + assets.font.width(text);
    painter.fill(
        &assets.white,
        Rect::new(caret.min(rect.x + rect.w - 3), rect.y + 5, 1, 10),
        WHITE,
    );
}

fn render_microsoft(painter: &mut Painter, assets: &Assets, ui: Ui, state: &State) {
    let center = ui.width / 2;
    let Some(auth) = state.auth.as_ref() else {
        assets.font.draw_centered(
            painter,
            "Not signed in",
            center,
            64,
            WHITE,
            true,
        );
        return;
    };
    match stage(auth) {
        Stage::Error => {
            let heading = if auth.renewing {
                "Session refresh failed"
            } else {
                "Sign-in failed"
            };
            assets
                .font
                .draw_centered(painter, heading, center, 64, ERROR, true);
            let mut y = 84;
            for line in assets
                .font
                .wrap(auth.error.as_deref().unwrap_or("unknown error"), ui.width - 60)
            {
                assets.font.draw_centered(painter, &line, center, y, TEXT, true);
                y += 10;
            }
            y += 6;
            for line in assets.font.wrap(APP_NOTE, ui.width - 60) {
                assets.font.draw_centered(painter, &line, center, y, MUTED, true);
                y += 10;
            }
        }
        Stage::Code => {
            // Only the device-code flow issues a code; a renewal goes straight
            // to the token endpoint, so this stage is always a sign-in.
            assets
                .font
                .draw_centered(painter, "Sign in with Microsoft", center, 64, WHITE, true);
            let url = auth.url.as_deref().unwrap_or("microsoft.com/link");
            assets.font.draw_centered(
                painter,
                &format!("Open {url}"),
                center,
                86,
                LINK,
                true,
            );
            assets.font.draw_centered(
                painter,
                &format!("and enter the code  {code}", code = auth.code.as_deref().unwrap_or("")),
                center,
                102,
                CODE,
                true,
            );
            assets.font.draw_centered(
                painter,
                "Waiting for Microsoft...",
                center,
                122,
                MUTED,
                true,
            );
            draw_activity_bar(painter, assets, center, 136);
            let mut y = 150;
            for line in assets.font.wrap(APP_NOTE, ui.width - 60) {
                assets.font.draw_centered(painter, &line, center, y, MUTED, true);
                y += 10;
            }
        }
        Stage::Connecting => {
            // A device-code request is a network round trip, so say what the
            // game is waiting for instead of showing a frozen page.
            let (heading, line) = if auth.renewing {
                (
                    "Refreshing Your Session",
                    "Renewing the Microsoft and Minecraft tokens...",
                )
            } else {
                (
                    "Signing in to Microsoft",
                    "Requesting a sign-in code from Microsoft...",
                )
            };
            assets
                .font
                .draw_centered(painter, heading, center, 64, WHITE, true);
            assets
                .font
                .draw_centered(painter, line, center, 86, TEXT, true);
            draw_activity_bar(painter, assets, center, 104);
            assets.font.draw_centered(
                painter,
                "This can take a few seconds.",
                center,
                118,
                MUTED,
                true,
            );
        }
    }
}

/// A moving segment in a track: the "still working" indicator while the
/// sign-in request or the approval is pending.
fn draw_activity_bar(painter: &mut Painter, assets: &Assets, center_x: i32, y: i32) {
    const WIDTH: i32 = 200;
    const SEGMENT: i32 = 56;
    let track = Rect::new(center_x - WIDTH / 2, y, WIDTH, 4);
    painter.fill(&assets.white, track, 0xFF30_3030);
    let phase = (animation_seconds() % 1.6) / 1.6;
    let start = track.x - SEGMENT + ((WIDTH + SEGMENT) as f64 * phase) as i32;
    let left = start.max(track.x);
    let right = (start + SEGMENT).min(track.x + WIDTH);
    if right > left {
        painter.fill(
            &assets.white,
            Rect::new(left, track.y, right - left, track.h),
            ACTIVE,
        );
    }
}

/// Seconds since the UI first animated a panel.
fn animation_seconds() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn render_assets(painter: &mut Painter, assets: &Assets, ui: Ui, state: &State, installed: bool) {
    let center = ui.width / 2;
    assets.font.draw_centered(
        painter,
        &format!("Minecraft {} assets", download::VERSION),
        center,
        LIST_TOP,
        WHITE,
        true,
    );
    assets.font.draw_centered(
        painter,
        if installed {
            "Installed and verified"
        } else {
            "Missing files - download required"
        },
        center,
        LIST_TOP + 18,
        if installed { MUTED } else { ERROR },
        true,
    );
    assets.font.draw_centered(
        painter,
        "Fetched from Mojang's public servers on first launch.",
        center,
        LIST_TOP + 36,
        MUTED,
        true,
    );

    if let Some(error) = &state.last_error {
        let mut y = LIST_TOP + 68;
        for line in assets.font.wrap(error, ui.width - 60) {
            assets.font.draw_centered(painter, &line, center, y, ERROR, true);
            y += 10;
        }
        return;
    }

    let Some(download) = &state.download else {
        assets.font.draw_centered(
            painter,
            "About 150 MB of textures, fonts and language files.",
            center,
            LIST_TOP + 82,
            MUTED,
            true,
        );
        return;
    };
    let progress = &download.progress;
    let bar = Rect::new(center - 120, 160, 240, 10);
    painter.fill(&assets.white, bar, 0xFFA0_A0A0);
    painter.fill(
        &assets.white,
        Rect::new(bar.x + 1, bar.y + 1, bar.w - 2, bar.h - 2),
        0xFF30_3030,
    );
    let filled = ((bar.w - 2) as f32 * progress.fraction()).round() as i32;
    if filled > 0 {
        painter.fill(
            &assets.white,
            Rect::new(bar.x + 1, bar.y + 1, filled, bar.h - 2),
            ACTIVE,
        );
    }
    let mut y = bar.y + 18;
    if let Some(error) = &progress.failed {
        for line in assets.font.wrap(error, ui.width - 60) {
            assets.font.draw_centered(painter, &line, center, y, ERROR, true);
            y += 10;
        }
        return;
    }
    assets.font.draw_centered(
        painter,
        &format!(
            "{}%  ({} / {} files)",
            (progress.fraction() * 100.0).round() as i32,
            progress.files_done,
            progress.files_total
        ),
        center,
        y,
        TEXT,
        true,
    );
    y += 14;
    for line in assets.font.wrap(&progress.message, ui.width - 60) {
        assets.font.draw_centered(painter, &line, center, y, MUTED, false);
        y += 10;
    }
}

fn action_for(id: u32) -> Action {
    match id {
        DONE_ID => Action::Pop,
        ADD_ID => Action::McAddAccount,
        REDOWNLOAD_ID => Action::McRedownload,
        OPEN_BROWSER_ID => Action::McOpenBrowser,
        BACK_ID => Action::McAuthBack,
        OFFLINE_ID => Action::McChooseOffline,
        MICROSOFT_ID => Action::McChooseMicrosoft,
        CREATE_ID => Action::McCreateOffline,
        _ if (TAB_BASE..TAB_BASE + TABS.len() as u32).contains(&id) => {
            Action::McTab((id - TAB_BASE) as usize)
        }
        _ if id >= DELETE_BASE => Action::McRemoveAccountAt((id - DELETE_BASE) as usize),
        _ => Action::None,
    }
}

pub fn click(
    ui: Ui,
    mouse: (i32, i32),
    accounts: &Accounts,
    state: &State,
    installed: bool,
    focus: &mut Option<u32>,
) -> Action {
    if let Some(Hit::Click(id)) = widgets(ui, accounts, state, installed).hit(mouse) {
        *focus = Some(id);
        return action_for(id);
    }
    // The icon's buttons are sprites, so their hits are resolved against the
    // row geometry instead of the widget list.
    if state.tab == 0 && state.mode == Mode::List {
        if let Some((index, part)) = account_row_at(ui, accounts, state, mouse) {
            return match part {
                RowPart::Play => Action::McPlayAccount(index),
                RowPart::Up => Action::McMoveAccount(index, true),
                RowPart::Down => Action::McMoveAccount(index, false),
            };
        }
    }
    Action::None
}

pub fn click_first_run(ui: Ui, mouse: (i32, i32), state: &State, focus: &mut Option<u32>) -> Action {
    match first_run_widgets(ui, state).hit(mouse) {
        Some(Hit::Click(id)) => {
            *focus = Some(id);
            action_for(id)
        }
        _ => Action::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State::default()
    }

    #[test]
    fn an_error_wins_over_a_visible_code() {
        // A poll that fails after Microsoft issued a code used to keep showing
        // "Waiting for Microsoft...", because the renderer looked at the code
        // first. The stage must pick the error.
        let mut state = state();
        state.auth = Some(Auth {
            rx: crate::accounts::begin_refresh(Account::offline("Steve")),
            url: Some("https://microsoft.com/link".to_owned()),
            code: Some("ABCD1234".to_owned()),
            error: Some("the sign-in code expired".to_owned()),
            renewing: false,
        });
        assert_eq!(stage(state.auth.as_ref().unwrap()), Stage::Error);
    }

    fn microsoft(msa_refresh: &str) -> Account {
        Account {
            name: "Steve".to_owned(),
            uuid: "uuid-steve".to_owned(),
            kind: accounts::Kind::Microsoft,
            access_token: "mc-token".to_owned(),
            msa_refresh: msa_refresh.to_owned(),
            expires_at: 42,
        }
    }

    #[test]
    fn play_renews_the_stored_session_instead_of_signing_in_again() {
        // Play used to drop the session and run the whole device-code flow
        // again, which asked the player to visit Microsoft on every launch.
        assert_eq!(play_session(&microsoft("refresh")), Session::Renew);
        assert_eq!(play_session(&Account::offline("Steve")), Session::Ready);
        // Only an account with nothing to renew with falls back to sign-in.
        assert_eq!(play_session(&microsoft("")), Session::SignIn);
    }

    #[test]
    fn the_chooser_offers_offline_and_microsoft() {
        let mut state = state();
        state.mode = Mode::Offline;
        state.username = TextInput {
            text: "Steve".to_owned(),
        };
        let ui = Ui::new(1280, 800, 3);
        let widgets = first_run_widgets(ui, &state);
        let ids = widgets.ids();
        assert!(ids.contains(&CREATE_ID), "offline form needs Create");
        assert!(ids.contains(&BACK_ID), "offline form needs Back");

        let ui = Ui::new(1280, 800, 3);
        let state = State {
            mode: Mode::Choose,
            ..State::default()
        };
        let ids = first_run_widgets(ui, &state).ids();
        assert!(ids.contains(&OFFLINE_ID));
        assert!(ids.contains(&MICROSOFT_ID));
    }

    #[test]
    fn account_rows_use_pack_style_icon_buttons_and_a_delete_button() {
        let mut accounts = Accounts::default();
        accounts.insert(Account::offline("Steve"));
        accounts.insert(Account::offline("Alex"));
        accounts.active = Some(0);
        let ui = Ui::new(1280, 800, 3);
        let state = State::default();
        let ids = widgets(ui, &accounts, &state, true).ids();
        for index in 0..2u32 {
            assert!(
                ids.contains(&(DELETE_BASE + index)),
                "every row keeps its own Delete button"
            );
        }
        assert!(ids.contains(&ADD_ID));

        // The icon's left half plays the account, the right half moves it.
        let list = list_rect(ui, &state);
        let icon = Rect::new(list.x + 2, row_top(0, state.scroll) + 2, ICON, ICON);
        assert_eq!(
            account_row_at(ui, &accounts, &state, (icon.x + 8, icon.y + 16)),
            Some((0, RowPart::Play))
        );
        assert_eq!(
            account_row_at(ui, &accounts, &state, (icon.x + 24, icon.y + 8)),
            Some((0, RowPart::Up))
        );
        assert_eq!(
            account_row_at(ui, &accounts, &state, (icon.x + 24, icon.y + 26)),
            Some((0, RowPart::Down))
        );
        // Outside the icon (the name area) there is no row action.
        assert_eq!(
            account_row_at(ui, &accounts, &state, (icon.x + 60, icon.y + 16)),
            None
        );
    }

    #[test]
    fn account_icon_buttons_use_the_pack_screen_cells() {
        // The three buttons are the pack screen's cells blitted whole over
        // the 32 px icon, so the two lists share one layout. The main arrow is
        // the play triangle (`select`), not the pack screen's left-pointing
        // deselect arrow (`unselect`); `move_up` is up and `move_down` down,
        // never the other way round, which is what made the hover highlight
        // appear to swap the two chevrons. Hover swaps in the `_highlighted`
        // sprite of the same cell.
        assert_eq!(icon_button_cell(RowPart::Play, false), PackCell::Select);
        assert_eq!(
            icon_button_cell(RowPart::Play, true),
            PackCell::SelectHighlighted
        );
        assert_eq!(icon_button_cell(RowPart::Up, false), PackCell::MoveUp);
        assert_eq!(icon_button_cell(RowPart::Down, false), PackCell::MoveDown);

        // The hit split is the pack screen's: left half plays the account,
        // right half moves the row, and the seam is the row's own action.
        let icon = Rect::new(0, 0, 32, 32);
        assert_eq!(icon_part(icon, (8, 16)), Some(RowPart::Play));
        assert_eq!(icon_part(icon, (15, 16)), Some(RowPart::Play));
        assert_eq!(icon_part(icon, (16, 8)), Some(RowPart::Up));
        assert_eq!(icon_part(icon, (16, 26)), Some(RowPart::Down));
        assert_eq!(icon_part(icon, (24, 16)), Some(RowPart::Play));
        assert_eq!(icon_part(icon, (32, 16)), None, "outside the icon");
    }

    #[test]
    fn long_account_lists_scroll_and_clamp() {
        let mut accounts = Accounts::default();
        for index in 0..12 {
            accounts.insert(Account::offline(&format!("Player{index}")));
        }
        let ui = Ui::new(854, 480, 2);
        let mut state = State::default();
        let max = max_scroll(ui, &accounts, &state);
        assert!(max > 0);
        // A wheel-down delta moves towards the end of the list, and the offset
        // cannot pass either end.
        scroll_accounts(ui, &accounts, &mut state, -1.0);
        assert_eq!(state.scroll, SCROLL_STEP);
        scroll_accounts(ui, &accounts, &mut state, -1.0);
        assert_eq!(state.scroll, 2 * SCROLL_STEP);
        state.scroll = max - 5;
        scroll_accounts(ui, &accounts, &mut state, -1.0);
        assert_eq!(state.scroll, max);
        state.scroll = 5;
        scroll_accounts(ui, &accounts, &mut state, 1.0);
        assert_eq!(state.scroll, 0);
        // Deleting most accounts clamps an offset left over from the old list.
        state.scroll = max;
        accounts.list.truncate(1);
        clamp_scroll(ui, &accounts, &mut state);
        assert_eq!(state.scroll, 0);
    }

    #[test]
    fn typing_an_offline_name_filters_and_limits_it() {
        let mut input = TextInput::default();
        for ch in "Steve_99!".chars() {
            input.push(ch);
        }
        assert_eq!(input.text, "Steve_99");
        assert!(input.ready());
        input.backspace();
        input.backspace();
        assert_eq!(input.text, "Steve_");
        input.clear();
        assert!(!input.ready(), "an empty name is not ready");
        assert_eq!(input.error(), None, "an empty field is not an error");
        for ch in "abcdefghijklmnopqrstuvwxyz".chars() {
            input.push(ch);
        }
        assert_eq!(input.text.chars().count(), accounts::OFFLINE_NAME_MAX);
    }
}

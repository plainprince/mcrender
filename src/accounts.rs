//! Microsoft accounts and their encrypted token store.
//!
//! Vanilla keeps its launcher tokens in plain text. Here the account list is a
//! JSON document sealed with AES-256-GCM under a key derived from this
//! machine's identifier, so copying the file to another computer (or reading it
//! out of a backup) does not hand over working tokens.
//!
//! Sign-in uses the Microsoft device-code flow: the game shows a short code,
//! the player enters it on Microsoft's page, and the worker thread polls for
//! the token. The Xbox Live / XSTS / Minecraft exchange is done by
//! `minecraft-msa-auth`, so this module only speaks OAuth and the profile API.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Nonce};
use md5::Md5;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const DEVICE_CODE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";
const SCOPE: &str = "XboxLive.signin offline_access";
/// Prism Launcher's public Azure application id. The legacy Live-Connect id
/// (`00000000402b5328`) is rejected by the `/consumers` device-code endpoint
/// now, while this registered app still accepts it. Microsoft's sign-in page
/// shows the name of the application behind the id, which is why it says
/// "Prism Launcher"; only an application of our own would change that.
/// Override with `MCRENDER_MSA_CLIENT_ID` to use one.
const DEFAULT_CLIENT_ID: &str = "c36a9fb6-4f2a-41ff-90bd-ae7cc92031eb";
const STORE_MAGIC: &[u8; 8] = b"MCREND01";
const FILE_NAME: &str = "mcrender-accounts.dat";

pub fn client_id() -> String {
    std::env::var("MCRENDER_MSA_CLIENT_ID").unwrap_or_else(|_| DEFAULT_CLIENT_ID.to_owned())
}

/// How an account proves who it is. Offline accounts never contact Microsoft;
/// their UUID is derived from the name, exactly like the offline launchers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Microsoft,
    Offline,
}

/// Player names are 3..=16 characters of `[A-Za-z0-9_]`, the same rule the
/// game applies; offline accounts use it too so a world accepts the name.
pub const OFFLINE_NAME_MIN: usize = 3;
pub const OFFLINE_NAME_MAX: usize = 16;

/// Why `name` cannot be used for an offline account, or `None` when it can.
pub fn offline_name_error(name: &str) -> Option<&'static str> {
    let length = name.chars().count();
    if length < OFFLINE_NAME_MIN {
        Some("A username needs at least 3 characters.")
    } else if length > OFFLINE_NAME_MAX {
        Some("A username may have at most 16 characters.")
    } else if !name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        Some("A username may only use letters, numbers and underscores.")
    } else {
        None
    }
}

/// Java's `UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(UTF-8))`:
/// the MD5 name UUID offline launchers and vanilla's own offline mode use, so
/// the same name is the same player in every world and on every server. The
/// result is undashed, matching the UUIDs the profile endpoint returns.
pub fn offline_uuid(name: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(b"OfflinePlayer:");
    hasher.update(name.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&hasher.finalize());
    // Java's `nameUUIDFromBytes` marks the digest as a version 3 (name based,
    // MD5) UUID with the IETF variant.
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Account {
    /// Minecraft player name from the profile endpoint.
    pub name: String,
    /// Minecraft player UUID, undashed.
    pub uuid: String,
    /// Microsoft or offline. Missing in stores written before offline mode
    /// existed, where every account was a Microsoft account.
    #[serde(default)]
    pub kind: Kind,
    /// Minecraft access token (the one a server would see). Empty offline.
    pub access_token: String,
    /// Microsoft refresh token; kept so the session can be renewed.
    #[serde(default)]
    pub msa_refresh: String,
    /// Unix time the Minecraft token expires at. Zero never expires.
    #[serde(default)]
    pub expires_at: u64,
}

impl Account {
    pub fn expired(&self) -> bool {
        self.expires_at != 0 && now_seconds() >= self.expires_at
    }

    pub fn is_offline(&self) -> bool {
        self.kind == Kind::Offline
    }

    /// An offline account: a local name and the UUID it maps to. It holds no
    /// token and never expires.
    pub fn offline(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            uuid: offline_uuid(name),
            kind: Kind::Offline,
            access_token: String::new(),
            msa_refresh: String::new(),
            expires_at: 0,
        }
    }
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Accounts {
    pub list: Vec<Account>,
    /// Index into `list` of the account a launch would use.
    pub active: Option<usize>,
}

impl Accounts {
    pub fn path(root: &Path) -> PathBuf {
        root.join(FILE_NAME)
    }

    /// Read and decrypt the store. A missing file is simply "no accounts"; a
    /// file that cannot be decrypted (another machine, or tampering) is
    /// reported and treated as empty instead of blocking startup.
    pub fn load(root: &Path) -> Self {
        let path = Self::path(root);
        let Ok(bytes) = std::fs::read(&path) else {
            return Self::default();
        };
        match decrypt(&bytes) {
            Ok(plain) => match serde_json::from_slice::<Self>(&plain) {
                Ok(mut accounts) => {
                    if accounts.active.is_some_and(|index| index >= accounts.list.len()) {
                        accounts.active = accounts.list.first().map(|_| 0);
                    }
                    accounts
                }
                Err(err) => {
                    eprintln!("[accounts] {}: {err}", path.display());
                    Self::default()
                }
            },
            Err(err) => {
                eprintln!("[accounts] {}: {err}", path.display());
                Self::default()
            }
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let path = Self::path(root);
        let plain = serde_json::to_vec(self).map_err(|err| err.to_string())?;
        let sealed = encrypt(&plain)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let part = path.with_extension("part");
        {
            let mut file =
                std::fs::File::create(&part).map_err(|err| format!("{}: {err}", part.display()))?;
            file.write_all(&sealed)
                .map_err(|err| format!("{}: {err}", part.display()))?;
        }
        std::fs::rename(&part, &path).map_err(|err| format!("{}: {err}", path.display()))
    }

    /// Point the active account at `index`. Returns false for an index that is
    /// not in the list.
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.list.len() {
            return false;
        }
        self.active = Some(index);
        true
    }

    /// Move an account one slot up or down. The active index follows the
    /// account it pointed at, so reordering never changes the selection.
    pub fn move_account(&mut self, index: usize, up: bool) -> bool {
        if index >= self.list.len() {
            return false;
        }
        let other = if up {
            match index.checked_sub(1) {
                Some(other) => other,
                None => return false,
            }
        } else {
            index + 1
        };
        if other >= self.list.len() {
            return false;
        }
        self.list.swap(index, other);
        self.active = match self.active {
            Some(active) if active == index => Some(other),
            Some(active) if active == other => Some(index),
            other => other,
        };
        true
    }

    /// Add a freshly authenticated account, replacing an older entry for the
    /// same player and selecting it.
    pub fn insert(&mut self, account: Account) {
        if let Some(index) = self.list.iter().position(|entry| {
            entry.uuid == account.uuid
                || (entry.kind == account.kind && entry.name == account.name)
        }) {
            self.list[index] = account;
            self.active = Some(index);
        } else {
            self.list.push(account);
            self.active = Some(self.list.len() - 1);
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index >= self.list.len() {
            return;
        }
        self.list.remove(index);
        self.active = match self.active {
            Some(active) if active == index => {
                if self.list.is_empty() {
                    None
                } else {
                    Some(active.min(self.list.len() - 1))
                }
            }
            Some(active) if active > index => Some(active - 1),
            other => other,
        };
    }
}

// ---------------------------------------------------------------------------
// Encryption
// ---------------------------------------------------------------------------

/// Key material mixed into the encryption key. The machine id keeps the file
/// from being useful after it is copied elsewhere; the fixed label separates
/// this key from anything else derived from the same id.
fn machine_key() -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"mcrender account store v1");
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(id) = std::fs::read_to_string(path) {
            hasher.update(id.trim().as_bytes());
            break;
        }
    }
    for var in ["COMPUTERNAME", "HOSTNAME", "USERNAME", "USER"] {
        if let Ok(value) = std::env::var(var) {
            hasher.update(value.as_bytes());
        }
    }
    if hasher.clone().finalize()[..].iter().all(|byte| *byte == 0) {
        // No usable machine identity: the OS randomness in the nonce still
        // protects the file from casual reading, which is what vanilla lacks.
        hasher.update(b"fallback");
    }
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn encrypt(plain: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(&machine_key()).map_err(|err| err.to_string())?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let sealed = cipher
        .encrypt(&nonce, plain)
        .map_err(|_| "could not encrypt the account store".to_owned())?;
    let mut out = Vec::with_capacity(STORE_MAGIC.len() + nonce.len() + sealed.len());
    out.extend_from_slice(STORE_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

fn decrypt(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < STORE_MAGIC.len() + 12 || &bytes[..STORE_MAGIC.len()] != STORE_MAGIC {
        return Err("not an mcrender account store".to_owned());
    }
    let cipher = Aes256Gcm::new_from_slice(&machine_key()).map_err(|err| err.to_string())?;
    let (nonce, sealed) = bytes[STORE_MAGIC.len()..].split_at(12);
    cipher
        .decrypt(Nonce::from_slice(nonce), sealed)
        .map_err(|_| "could not decrypt the account store (was it copied from another machine?)".to_owned())
}

// ---------------------------------------------------------------------------
// Device-code sign-in
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum AuthEvent {
    /// Show this URL and code while the worker polls Microsoft.
    Code { url: String, code: String },
    Logged(Box<Account>),
    /// Renewed an existing entry. The store matches it by UUID, so an account
    /// that was reordered in the list meanwhile still gets its new token.
    Refreshed(Box<Account>),
    Failed(String),
}

/// Microsoft answers a device-code poll with HTTP 400 and an
/// `authorization_pending` body until the player has approved the sign-in, so
/// status codes must be returned instead of aborting the request.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into()
}

/// The useful sentence from an OAuth error body. Microsoft appends trace ids
/// and `AADSTS` codes to `error_description`, which are noise in the UI.
fn oauth_message(raw: &[u8]) -> String {
    let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(raw) else {
        return String::from_utf8_lossy(raw).trim().to_owned();
    };
    if let Some(description) = parsed["error_description"].as_str() {
        let sentence = description.split(" Trace ID:").next().unwrap_or("").trim();
        if !sentence.is_empty() {
            return sentence.to_owned();
        }
    }
    let error = parsed["error"].as_str().unwrap_or("").trim();
    if error.is_empty() {
        String::from_utf8_lossy(raw).trim().to_owned()
    } else {
        error.to_owned()
    }
}

fn form_post(agent: &ureq::Agent, url: &str, body: &str) -> Result<Vec<u8>, String> {
    let mut response = agent
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .send(body.as_bytes())
        .map_err(|err| err.to_string())?;
    response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()
        .map_err(|err| err.to_string())
}

fn urlencode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    #[serde(default = "default_interval")]
    interval: u64,
}

fn default_interval() -> u64 {
    5
}

#[derive(Deserialize, Debug)]
struct TokenResponse {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

impl TokenResponse {
    /// `error` with its description in one readable line.
    fn describe(&self) -> String {
        let description = self
            .error_description
            .split(" Trace ID:")
            .next()
            .unwrap_or("")
            .trim();
        match (self.error.as_str(), description.is_empty()) {
            ("", _) => "unknown error".to_owned(),
            (code, true) => code.to_owned(),
            (code, false) => format!("{code}: {description}"),
        }
    }
}

/// Start a device-code sign-in. The worker sends `Code` as soon as Microsoft
/// answers, then `Logged` or `Failed`.
pub fn begin_login() -> Receiver<AuthEvent> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Err(err) = login_worker(&tx) {
            let _ = tx.send(AuthEvent::Failed(err));
        }
    });
    rx
}

fn login_worker(tx: &Sender<AuthEvent>) -> Result<(), String> {
    let agent = agent();
    let body = format!(
        "client_id={}&scope={}",
        urlencode(&client_id()),
        urlencode(SCOPE)
    );
    let raw = form_post(&agent, DEVICE_CODE_URL, &body)?;
    let code: DeviceCode = serde_json::from_slice(&raw).map_err(|_| {
        format!("Microsoft refused the sign-in request: {}", oauth_message(&raw))
    })?;
    let _ = tx.send(AuthEvent::Code {
        url: code.verification_uri.clone(),
        code: code.user_code.clone(),
    });

    let deadline = Instant::now() + Duration::from_secs(code.expires_in.max(60));
    let mut interval = Duration::from_secs(code.interval.max(1));
    loop {
        if Instant::now() >= deadline {
            return Err("the sign-in code expired".to_owned());
        }
        std::thread::sleep(interval);
        let body = format!(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&device_code={}&client_id={}",
            urlencode(&code.device_code),
            urlencode(&client_id())
        );
        let raw = form_post(&agent, TOKEN_URL, &body)?;
        let token: TokenResponse = serde_json::from_slice(&raw).unwrap_or(TokenResponse {
            access_token: String::new(),
            refresh_token: String::new(),
            expires_in: 0,
            error: "unreadable response".to_owned(),
            error_description: String::new(),
        });
        if !token.access_token.is_empty() {
            let account = finish_account(&agent, &token.access_token, &token.refresh_token, token.expires_in)?;
            let _ = tx.send(AuthEvent::Logged(Box::new(account)));
            return Ok(());
        }
        match token.error.as_str() {
            // The player has not approved the sign-in yet: keep polling.
            "authorization_pending" => continue,
            "slow_down" => interval += Duration::from_secs(5),
            "" => return Err("Microsoft returned no sign-in token".to_owned()),
            "expired_token" => {
                return Err("the sign-in code expired; start the sign-in again".to_owned())
            }
            "authorization_declined" => {
                return Err("the sign-in was declined on Microsoft's page".to_owned())
            }
            _ => return Err(format!("sign-in failed: {}", token.describe())),
        }
    }
}

/// Renew a stored account with its Microsoft refresh token.
pub fn begin_refresh(account: Account) -> Receiver<AuthEvent> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let event = match refresh_worker(&account) {
            Ok(updated) => AuthEvent::Refreshed(Box::new(updated)),
            Err(err) => AuthEvent::Failed(err),
        };
        let _ = tx.send(event);
    });
    rx
}

fn refresh_worker(account: &Account) -> Result<Account, String> {
    if account.msa_refresh.is_empty() {
        return Err("this account has no refresh token; sign in again".to_owned());
    }
    let agent = agent();
    let body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}&scope={}",
        urlencode(&account.msa_refresh),
        urlencode(&client_id()),
        urlencode(SCOPE)
    );
    let raw = form_post(&agent, TOKEN_URL, &body)?;
    let token: TokenResponse = serde_json::from_slice(&raw)
        .map_err(|_| "could not read the renewed Microsoft token".to_owned())?;
    if token.access_token.is_empty() {
        return Err(format!(
            "could not renew the session ({})",
            token.describe()
        ));
    }
    let refresh = if token.refresh_token.is_empty() {
        account.msa_refresh.clone()
    } else {
        token.refresh_token.clone()
    };
    let mut updated = finish_account(&agent, &token.access_token, &refresh, token.expires_in)?;
    // The profile endpoint returns the same player; keep the stored identity
    // if the renewed token somehow cannot read it.
    if updated.uuid.is_empty() {
        updated.name = account.name.clone();
        updated.uuid = account.uuid.clone();
    }
    Ok(updated)
}

fn finish_account(
    agent: &ureq::Agent,
    msa_access: &str,
    refresh: &str,
    expires_in: u64,
) -> Result<Account, String> {
    let flow = minecraft_msa_auth::MinecraftAuthorizationFlow::new(
        minecraft_msa_auth::UreqClient::default(),
    );
    let minecraft = flow
        .exchange_microsoft_token(msa_access)
        .map_err(|err| format!("Xbox/Minecraft sign-in failed: {err}"))?;
    let access_token: String = minecraft.access_token().clone().into();
    let expires_in = if expires_in == 0 {
        minecraft.expires_in() as u64
    } else {
        expires_in
    };

    let mut response = agent
        .get(PROFILE_URL)
        .header("Authorization", format!("Bearer {access_token}"))
        .call()
        .map_err(|err| format!("could not reach the Minecraft profile service: {err}"))?;
    let status = response.status();
    let raw = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()
        .map_err(|err| format!("could not read the Minecraft profile: {err}"))?;
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 | 403 => "Microsoft signed you in, but Minecraft rejected the token".to_owned(),
            404 => "this Microsoft account does not own Minecraft: Java Edition".to_owned(),
            other => format!("the Minecraft profile request failed (HTTP {other})"),
        });
    }
    let profile: serde_json::Value = serde_json::from_slice(&raw)
        .map_err(|_| "could not read the Minecraft profile".to_owned())?;
    let name = profile["name"].as_str().unwrap_or("Player").to_owned();
    let uuid = profile["id"].as_str().unwrap_or_default().to_owned();

    Ok(Account {
        name,
        uuid,
        kind: Kind::Microsoft,
        access_token,
        msa_refresh: refresh.to_owned(),
        expires_at: now_seconds() + expires_in,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("mcrender-accounts-test").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample(name: &str) -> Account {
        Account {
            name: name.to_owned(),
            uuid: format!("uuid-{name}"),
            kind: Kind::Microsoft,
            access_token: "mc-token".to_owned(),
            msa_refresh: "msa-refresh".to_owned(),
            expires_at: 42,
        }
    }

    /// The offline UUID is the one every offline launcher generates: a Java
    /// name UUID over `OfflinePlayer:<name>`. `b50ad385-...` is the widely
    /// published offline UUID of "Notch", which pins the algorithm down.
    #[test]
    fn offline_uuids_match_java_name_uuids() {
        assert_eq!(offline_uuid("Notch"), "b50ad385829d3141a2167e7d7539ba7f");
        assert_eq!(offline_uuid("Steve"), "5627dd98e6be3c21b8a8e92344183641");
        // Different names must not collide, and case matters.
        assert_ne!(offline_uuid("Steve"), offline_uuid("steve"));
        assert_eq!(offline_uuid("Steve").len(), 32);
    }

    #[test]
    fn offline_accounts_never_expire_and_store_their_kind() {
        let root = temp_root("offline");
        let account = Account::offline("Steve");
        assert!(account.is_offline());
        assert!(!account.expired());
        assert!(account.access_token.is_empty());

        let mut accounts = Accounts::default();
        accounts.insert(account);
        accounts.save(&root).unwrap();
        let loaded = Accounts::load(&root);
        assert_eq!(loaded.list.len(), 1);
        assert!(loaded.list[0].is_offline());
        assert_eq!(loaded.list[0].uuid, offline_uuid("Steve"));
    }

    #[test]
    fn offline_names_follow_the_player_name_rule() {
        assert!(offline_name_error("Steve").is_none());
        assert!(offline_name_error("a_b9").is_none());
        assert!(offline_name_error("ab").is_some());
        assert!(offline_name_error("seventeen_chars_xx").is_some());
        assert!(offline_name_error("two words").is_some());
    }

    #[test]
    fn reordering_keeps_the_active_account_selected() {
        let mut accounts = Accounts::default();
        accounts.insert(sample("Steve"));
        accounts.insert(sample("Alex"));
        accounts.insert(sample("Herobrine"));
        accounts.select(1);
        assert!(accounts.move_account(1, true));
        assert_eq!(accounts.list[0].name, "Alex");
        assert_eq!(accounts.active, Some(0));
        assert_eq!(accounts.list[accounts.active.unwrap()].name, "Alex");
        assert!(accounts.move_account(0, false));
        assert_eq!(accounts.list[1].name, "Alex");
        assert_eq!(accounts.active, Some(1));
        // The ends of the list cannot move further out.
        assert!(!accounts.move_account(0, true));
        assert!(!accounts.move_account(2, false));
        assert!(!accounts.move_account(9, false));
    }

    #[test]
    fn an_offline_account_does_not_replace_a_microsoft_account() {
        let mut accounts = Accounts::default();
        accounts.insert(sample("Steve"));
        accounts.insert(Account::offline("Steve"));
        assert_eq!(accounts.list.len(), 2);
        assert!(accounts.list[0].is_offline() == false);
        assert!(accounts.list[1].is_offline());
    }

    #[test]
    fn encrypted_store_round_trips_and_hides_tokens() {
        let root = temp_root("roundtrip");
        let mut accounts = Accounts::default();
        accounts.insert(sample("Steve"));
        accounts.insert(sample("Alex"));
        accounts.active = Some(1);
        accounts.save(&root).unwrap();

        let raw = std::fs::read(Accounts::path(&root)).unwrap();
        assert!(raw.starts_with(STORE_MAGIC));
        assert!(
            !raw.windows(9).any(|window| window == b"mc-token"),
            "the access token must not appear in the file"
        );

        let loaded = Accounts::load(&root);
        assert_eq!(loaded.list, accounts.list);
        assert_eq!(loaded.active, Some(1));
        assert_eq!(loaded.list[1].name, "Alex");
    }

    #[test]
    fn tampering_is_rejected_instead_of_yielding_garbage() {
        let root = temp_root("tamper");
        let mut accounts = Accounts::default();
        accounts.insert(sample("Steve"));
        accounts.save(&root).unwrap();
        let mut raw = std::fs::read(Accounts::path(&root)).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0x40;
        std::fs::write(Accounts::path(&root), raw).unwrap();
        assert!(Accounts::load(&root).list.is_empty());
    }

    #[test]
    fn removing_the_active_account_selects_a_neighbour() {
        let mut accounts = Accounts::default();
        accounts.insert(sample("Steve"));
        accounts.insert(sample("Alex"));
        accounts.insert(sample("Herobrine"));
        accounts.active = Some(1);
        accounts.remove(1);
        assert_eq!(accounts.list.len(), 2);
        assert_eq!(accounts.active, Some(1));
        assert_eq!(accounts.list[1].name, "Herobrine");
        accounts.remove(0);
        assert_eq!(accounts.active, Some(0));
        accounts.remove(0);
        assert_eq!(accounts.active, None);
    }

    /// Network test, ignored by default: Microsoft answers an unapproved
    /// device-code poll with HTTP 400 and an OAuth error body. That body must
    /// come back as a readable response, not a transport error, or the flow
    /// would abort on its first poll instead of waiting for the player.
    #[test]
    #[ignore]
    fn a_poll_error_body_is_read_instead_of_aborting() {
        let agent = agent();
        let body = format!(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&device_code=bogus&client_id={}",
            urlencode(&client_id())
        );
        let raw = form_post(&agent, TOKEN_URL, &body)
            .expect("an HTTP 400 poll must not be a transport error");
        let token: TokenResponse = serde_json::from_slice(&raw).unwrap();
        eprintln!("poll error code: {} ({})", token.error, token.describe());
        assert!(!token.error.is_empty(), "expected an OAuth error code");
    }

    /// Network test, ignored by default: proves that Microsoft issues a device
    /// code for the built-in client id and that the worker reports it.
    #[test]
    #[ignore]
    fn device_code_flow_returns_a_code() {
        let rx = begin_login();
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(AuthEvent::Code { url, code }) => {
                assert!(url.starts_with("https://"), "unexpected url {url}");
                assert!(!code.is_empty());
            }
            other => panic!("expected a device code, got {other:?}"),
        }
    }

    #[test]
    fn signing_in_the_same_player_replaces_the_entry() {
        let mut accounts = Accounts::default();
        accounts.insert(sample("Steve"));
        let mut again = sample("Steve");
        again.access_token = "new-token".to_owned();
        accounts.insert(again);
        assert_eq!(accounts.list.len(), 1);
        assert_eq!(accounts.list[0].access_token, "new-token");
        assert_eq!(accounts.active, Some(0));
    }
}

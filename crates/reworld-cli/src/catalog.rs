mod docs;
pub mod files;
mod providers;
pub mod requests;
mod requirements;
use providers::{Archive, provider};
pub mod setup;
use super::{Output, escape};
use base64::{Engine, engine::general_purpose::STANDARD};
use reworld_core::{Error, Result, sha256};
use reworld_gta6::native::{Package, package};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;

pub const KINDS: &[&str] = &["setup", "mod", "asset", "wiki", "mechanic", "preset"];
const MAX: u64 = 64 * 1024 * 1024;
type Reply = ureq::http::Response<ureq::Body>;

#[derive(clap::Args, Default)]
pub struct Query {
    /// Search titles, descriptions, tags and authors.
    pub query: Option<String>,
    #[arg(long)]
    pub game: Option<String>,
    #[arg(long)]
    pub kind: Option<String>,
    #[arg(long = "type")]
    pub asset_type: Option<String>,
    #[arg(long, default_value_t = 0)]
    pub offset: u32,
}
#[derive(clap::Args)]
pub struct Publish {
    pub file: PathBuf,
    /// Optional UTF-8 README.md for this release.
    #[arg(long)]
    pub card: Option<PathBuf>,
    /// Attach an image referenced by filename in the card (repeat up to six times).
    #[arg(long, requires = "card")]
    pub image: Vec<PathBuf>,
    #[arg(long)]
    pub slug: String,
    #[arg(long)]
    pub version: String,
    #[arg(long)]
    pub game: String,
    #[arg(long)]
    pub title: String,
    #[arg(long)]
    pub summary: String,
    #[arg(long)]
    pub kind: String,
    #[arg(long = "type")]
    pub asset_type: Option<String>,
    /// Confirm publication rights. Unknown rights cannot be uploaded.
    #[arg(long,value_parser=["original","redistributable"])]
    pub rights: String,
    #[arg(long)]
    pub source: Option<String>,
}
#[derive(clap::Subcommand)]
pub enum Auth {
    /// Start browser approval. JSON clients receive instructions without waiting.
    Login,
    /// Complete a pending browser approval once.
    Finish,
    Status,
    Logout,
}
pub(crate) fn home() -> Result<PathBuf> {
    if let Some(p) = env::var_os("RW_HOME") {
        return Ok(p.into());
    }
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(|p| PathBuf::from(p).join(".reworld"))
        .ok_or_else(|| Error::new("NO_HOME", "Set RW_HOME.", 4))
}
fn io_error(_: impl std::fmt::Display) -> Error {
    Error::new(
        "REGISTRY_ERROR",
        "Could not contact the Reworld registry. Check RW_ORIGIN.",
        6,
    )
}
fn invalid() -> Error {
    Error::new("BAD_RESPONSE", "Invalid registry response.", 6)
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().ok_or_else(invalid)
}
fn display_ref(v: &Value) -> Result<&str> {
    field(v, "publicRef").or_else(|_| field(v, "ref"))
}
fn immutable_owner(author: &str) -> bool {
    author.eq_ignore_ascii_case("reworld")
        || providers::pins().any(|pin| {
            pin.reference
                .split_once('/')
                .is_some_and(|(owner, _)| author.eq_ignore_ascii_case(owner))
        })
        || (author.len() == 22
            && author.starts_with("u-")
            && author[2..].bytes().all(|c| c.is_ascii_hexdigit()))
}
pub(crate) fn store(path: &Path, v: &Value) -> Result<()> {
    let dir = path.parent().ok_or_else(invalid)?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(v.to_string().as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}
fn remove(path: &Path) -> Result<()> {
    if path.try_exists()? {
        fs::remove_file(path)?;
    }
    Ok(())
}
fn parse(mut r: Reply) -> Result<Value> {
    let s = r.status();
    let v: Value = r
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_json()
        .map_err(|_| invalid())?;
    if s.is_success() {
        return Ok(v);
    }
    let (code, exit) = match s.as_u16() {
        401 | 403 => ("AUTH_REQUIRED", 4),
        409 => ("RELEASE_EXISTS", 3),
        404 => ("NOT_FOUND", 6),
        _ => ("REGISTRY_REJECTED", 6),
    };
    Err(Error::new(
        code,
        escape(
            v["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .unwrap_or("Request rejected."),
        ),
        exit,
    ))
}
pub struct Client {
    agent: ureq::Agent,
    origin: String,
    creds: PathBuf,
    pending: PathBuf,
}
impl Client {
    pub fn new() -> Result<Self> {
        let dir = home()?;
        let url = env::var("RW_ORIGIN")
            .ok()
            .or_else(|| fs::read_to_string(dir.join("origin")).ok())
            .unwrap_or_else(|| "https://reworld.dev".into());
        let bad = || {
            Error::new(
                "BAD_ORIGIN",
                "Set RW_ORIGIN to an HTTPS origin or loopback HTTP.",
                2,
            )
        };
        let u = Url::parse(url.trim()).map_err(|_| bad())?;
        if !(u.scheme() == "https"
            || (u.scheme() == "http"
                && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
            || u.path() != "/"
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            return Err(bad());
        }
        let origin = u.origin().ascii_serialization();
        let scoped = dir.join(sha256(origin.as_bytes()));
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Ok(Self {
            agent,
            origin,
            creds: scoped.join("credentials.json"),
            pending: scoped.join("pending.json"),
        })
    }
    fn endpoint(&self, path: &str, pairs: &[(&str, &str)]) -> Result<String> {
        Url::parse_with_params(&format!("{}{path}", self.origin), pairs)
            .map(String::from)
            .map_err(|_| invalid())
    }
    fn token(&self) -> Result<String> {
        if !self.creds.try_exists()? {
            return Err(Error::new("AUTH_REQUIRED", "Run rw auth login first.", 4));
        }
        let v: Value = serde_json::from_slice(&fs::read(&self.creds)?).map_err(|_| invalid())?;
        Ok(format!("Bearer {}", field(&v, "token")?))
    }
    pub fn games(&self, query: Option<&str>, offset: u32) -> Result<Output> {
        let url = self.endpoint(
            "/api/games",
            &[
                ("q", query.unwrap_or_default()),
                ("offset", &offset.to_string()),
            ],
        )?;
        let data = parse(self.agent.get(url).call().map_err(io_error)?)?;
        let items = data["items"].as_array().ok_or_else(invalid)?;
        let total = data["total"].as_u64().ok_or_else(invalid)?;
        let mut lines = vec![format!(
            "{total} {}",
            if total == 1 { "game" } else { "games" }
        )];
        for game in items {
            let count = game["mods"].as_u64().ok_or_else(invalid)?;
            lines.push(format!(
                "{}  {}  {} {}",
                escape(field(game, "id")?),
                escape(field(game, "name")?),
                count,
                if count == 1 { "mod" } else { "mods" }
            ));
        }
        if let Some(next) = data["next"].as_u64() {
            lines.push(format!("More games available with --offset {next}"));
        }
        Ok(Output {
            data,
            human: lines.join("\n"),
        })
    }
    pub fn search(&self, q: Query) -> Result<Output> {
        let offset = q.offset.to_string();
        let url = self.endpoint(
            "/api/items",
            &[
                ("q", q.query.as_deref().unwrap_or("")),
                ("kind", q.kind.as_deref().unwrap_or("")),
                ("game", q.game.as_deref().unwrap_or("")),
                ("type", q.asset_type.as_deref().unwrap_or("")),
                ("offset", &offset),
            ],
        )?;
        let data = parse(self.agent.get(url).call().map_err(io_error)?)?;
        let items = data["items"].as_array().ok_or_else(invalid)?;
        let mut lines = vec![format!("{} results", items.len())];
        for i in items {
            lines.push(format!(
                "{}  {}  {}  {}",
                escape(display_ref(i)?),
                escape(field(i, "game")?),
                escape(field(i, "kind")?),
                escape(field(i, "title")?)
            ))
        }
        Ok(Output {
            data,
            human: lines.join("\n"),
        })
    }
    pub fn item(&self, r: &str) -> Result<Value> {
        let v = parse(
            self.agent
                .get(self.endpoint("/api/item", &[("ref", r)])?)
                .call()
                .map_err(io_error)?,
        )?;
        let resolved = field(&v, "ref")?;
        if resolved != r {
            let (project, version) = resolved.split_once('@').ok_or_else(invalid)?;
            let (owner, slug) = project.split_once('/').ok_or_else(invalid)?;
            let (requested, pin) = r.split_once('@').map_or((r, None), |(n, v)| (n, Some(v)));
            let (author, name) = requested.split_once('/').ok_or_else(invalid)?;
            // Only allow a username alias for the same project and requested version.
            // Provider references and old immutable owner IDs cannot be remapped.
            if !setup::is_ref(resolved)
                || (owner != field(&v, "owner")?
                    && !(project == "reworld/homestead"
                        && v["owner"] == "seven"
                        && v["author"] == "seven"))
                || slug != name
                || pin.is_some_and(|p| p != version)
                || (author != owner
                    && !(project == "reworld/homestead"
                        && author == "seven"
                        && v["author"] == "seven")
                    && (immutable_owner(author)
                        || !author.eq_ignore_ascii_case(field(&v, "author")?)))
            {
                return Err(invalid());
            }
        }
        Ok(v)
    }
    pub fn inspect(&self, r: &str) -> Result<Output> {
        let data = self.item(r)?;
        Ok(Output {
            human: format!(
                "{}  {}\n{}\nDigest or provider  {}{}",
                escape(display_ref(&data)?),
                escape(field(&data, "title")?),
                escape(field(&data, "summary")?),
                escape(
                    data["sha256"]
                        .as_str()
                        .or_else(|| data["source"].as_str())
                        .unwrap_or("reference only")
                ),
                requirements::describe(&data)
            ),
            data,
        })
    }
    pub fn bytes(&self, item: &Value) -> Result<Vec<u8>> {
        let r = field(item, "ref")?;
        if let Some(p) = provider(item)?
            && !providers::mirrored(item)?
        {
            return self.provider_bytes(p);
        }
        let size = item["size"].as_u64().ok_or_else(invalid)?;
        let mut query = vec![("ref", r)];
        let limit = if providers::mirrored(item)? {
            if item["mirror"]["packages"].is_array() {
                query.push(("file", field(item, "filename")?));
            }
            128 << 20
        } else {
            MAX
        };
        if size > limit {
            return Err(Error::invalid("File exceeds download limit."));
        }
        self.verified_file("/api/file", &query, size, field(item, "sha256")?)
    }
    fn verified_file(
        &self,
        route: &str,
        query: &[(&str, &str)],
        size: u64,
        digest: &str,
    ) -> Result<Vec<u8>> {
        let mut reply = self
            .agent
            .get(self.endpoint(route, query)?)
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(io_error)?;
        if !reply.status().is_success() {
            return Err(Error::new(
                "FILE_UNAVAILABLE",
                "This release has no hosted file. Check its source.",
                6,
            ));
        }
        let mut b = vec![];
        reply
            .body_mut()
            .as_reader()
            .take(size + 1)
            .read_to_end(&mut b)?;
        if b.len() as u64 != size || sha256(&b) != digest {
            return Err(Error::mismatch("Download"));
        }
        Ok(b)
    }
    // No registry credentials and no URLs from setup manifests. Only the
    // creator's reviewed endpoint and its exact CDN destination are allowed.
    fn provider_bytes(&self, p: Archive<'_>) -> Result<Vec<u8>> {
        let failed = || {
            Error::new(
                "PROVIDER_UNAVAILABLE",
                "Could not fetch the pinned release. Check the creator’s release page.",
                6,
            )
        };
        // Large creator archives can take longer than a metadata request.
        let fetch = |url: &str| {
            self.agent
                .get(url)
                .config()
                .timeout_global(Some(Duration::from_secs(600)))
                .build()
                .call()
                .map_err(|_| failed())
        };
        let mut reply = fetch(p.archive)?;
        if reply.status().is_redirection() {
            let location = reply
                .headers()
                .get("Location")
                .and_then(|v| v.to_str().ok())
                .filter(|url| p.allows_redirect(url))
                .ok_or_else(failed)?;
            reply = fetch(location)?;
        }
        if reply.status() != 200 {
            return Err(failed());
        }
        let mut b = Vec::with_capacity(p.size as usize);
        reply
            .body_mut()
            .as_reader()
            .take(p.size + 1)
            .read_to_end(&mut b)
            .map_err(|_| failed())?;
        if b.len() as u64 != p.size || sha256(&b) != p.sha256 {
            return Err(Error::mismatch("Provider archive"));
        }
        Ok(b)
    }
    pub fn stage_bytes(p: &Package) -> Result<Vec<u8>> {
        Self::package_bytes(p, false)
    }
    pub fn play_bytes(p: &Package) -> Result<Vec<u8>> {
        Self::package_bytes(p, true)
    }
    fn package_bytes(p: &Package, cache: bool) -> Result<Vec<u8>> {
        let cached = home()?.join("library").join(p.sha256);
        if cached.try_exists()? {
            let meta = cached.symlink_metadata()?;
            if !meta.is_file() || meta.len() != p.size {
                return Err(Error::mismatch("Cached archive"));
            }
            let mut b = Vec::new();
            fs::File::open(cached)?
                .take(p.size + 1)
                .read_to_end(&mut b)?;
            // The adapter hashes both cached and manually supplied bytes before opening.
            return Ok(b);
        }
        let bytes = Self::new()?.provider_bytes(p.into())?;
        if cache {
            fs::create_dir_all(cached.parent().ok_or_else(invalid)?)?;
            persist_bytes(&cached, &bytes)?;
        }
        Ok(bytes)
    }
    pub fn play_digest(&self, reference: &str) -> Result<String> {
        let item = self.item(reference)?;
        if item["game"] != "gta6"
            || item["kind"] != "setup"
            || item["size"].as_u64().unwrap_or(u64::MAX) > 256 * 1024
        {
            return Err(Error::new(
                "UNSUPPORTED_SETUP",
                "Choose a pinned GTA VI setup.",
                3,
            ));
        }
        let bytes = self.bytes(&item)?;
        setup::play_recipe(&bytes)?;
        self.validate_setup(&bytes, "gta6")?;
        Ok(sha256(&bytes))
    }
    pub fn read(&self, r: &str) -> Result<Output> {
        let item = self.item(r)?;
        if !matches!(
            item["kind"].as_str(),
            Some("wiki" | "mechanic" | "setup" | "preset")
        ) || item["size"].as_u64().unwrap_or(u64::MAX) > 256 * 1024
        {
            return Err(Error::invalid(
                "Use download for binary assets or large files.",
            ));
        }
        let body = String::from_utf8(self.bytes(&item)?).map_err(|_| invalid())?;
        Ok(Output {
            human: body.lines().map(escape).collect::<Vec<_>>().join("\n"),
            data: json!({"item":item,"text":body}),
        })
    }
    pub fn download(&self, r: &str, out: Option<PathBuf>, pin: Option<&str>) -> Result<Output> {
        self.download_file(r, out, pin, None)
    }
    pub fn download_file(
        &self,
        r: &str,
        out: Option<PathBuf>,
        pin: Option<&str>,
        file: Option<&str>,
    ) -> Result<Output> {
        let mut item = self.item(r)?;
        providers::select(&mut item, file)?;
        if pin.is_some_and(|s| Some(s) != item["sha256"].as_str()) {
            return Err(Error::mismatch("Pinned artifact"));
        }
        let b = self.bytes(&item)?;
        self.save_download(item, out, &b, false)
    }
    pub fn download_source(
        &self,
        r: &str,
        out: Option<PathBuf>,
        pin: Option<&str>,
    ) -> Result<Output> {
        let item = self.item(r)?;
        let src = &item["mirror"]["source"];
        let digest = src["sha256"]
            .as_str()
            .ok_or_else(|| Error::invalid("No corresponding source archive for this release."))?;
        let size = src["size"]
            .as_u64()
            .filter(|s| *s > 0 && *s <= 128 << 20)
            .ok_or_else(invalid)?;
        if pin.is_some_and(|p| p != digest) {
            return Err(Error::mismatch("Pinned source"));
        }
        let b = self.verified_file(
            "/api/source",
            &[("ref", field(&item, "ref")?)],
            size,
            digest,
        )?;
        self.save_download(item, out, &b, true)
    }
    fn save_download(
        &self,
        item: Value,
        out: Option<PathBuf>,
        b: &[u8],
        source: bool,
    ) -> Result<Output> {
        let notices = if item["mirror"].is_null() {
            None
        } else {
            let digest = field(&item["mirror"], "noticesSha256")?;
            let mut response = self
                .agent
                .get(self.endpoint("/api/notices", &[("ref", field(&item, "ref")?)])?)
                .header("Accept-Encoding", "identity")
                .call()
                .map_err(io_error)?;
            let mut text = Vec::new();
            response
                .body_mut()
                .as_reader()
                .take(256 * 1024 + 1)
                .read_to_end(&mut text)?;
            if text.is_empty() || text.len() > 256 * 1024 || sha256(&text) != digest {
                return Err(Error::mismatch("Release notices"));
            }
            let dir = home()?.join("licenses");
            fs::create_dir_all(&dir)?;
            let dest = dir.join(format!("{digest}.txt"));
            persist_bytes(&dest, &text)?;
            Some(dest)
        };
        let dir = home()?.join("library");
        let p = match out {
            Some(p) => p,
            None => {
                fs::create_dir_all(&dir)?;
                dir.join(sha256(b))
            }
        };
        persist_bytes(&p, b)?;
        let mut human = format!(
            "Verified {} → {}",
            escape(display_ref(&item)?),
            escape(&p.display().to_string())
        );
        if let Some(dest) = &notices {
            human.push_str(&format!(
                "
License notices → {}",
                escape(&dest.display().to_string())
            ));
        }
        if !source && item["mirror"]["source"].is_object() {
            human.push_str(&format!(
                "
Corresponding source → rw download {} --source",
                escape(display_ref(&item)?)
            ));
        }
        Ok(Output {
            human,
            data: json!({"item":item,"output":p,"verified":true,"notices":notices,"source":source,"sha256":sha256(b)}),
        })
    }
    pub fn upload(&self, p: Publish) -> Result<Output> {
        let auth = self.token()?;
        let meta = p.file.symlink_metadata()?;
        if !meta.is_file() || meta.len() > MAX {
            return Err(Error::invalid("Choose a regular file up to 64 MiB."));
        }
        let mut b = Vec::new();
        fs::File::open(&p.file)?.take(MAX + 1).read_to_end(&mut b)?;
        if b.len() as u64 > MAX {
            return Err(Error::invalid("Upload exceeds 64 MiB"));
        }
        if p.kind == "setup" {
            self.validate_setup(&b, &p.game)?;
        }
        let hash = sha256(&b);
        if reworld_gta6::native::reference_only(&hash)
            || providers::pins().any(|pin| pin.sha256 == hash)
        {
            return Err(Error::new(
                "REFERENCE_ONLY",
                "Share the pinned provider reference. This file cannot be mirrored.",
                4,
            ));
        }
        let filename = p.file.file_name().and_then(|n| n.to_str()).filter(|n| {
            n.len() <= 120
                && n.starts_with(|c: char| c.is_ascii_alphanumeric())
                && n.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._ -".contains(&b))
        });
        let mut item = json!({"slug":p.slug,"version":p.version,"game":p.game,"kind":p.kind,"assetType":p.asset_type,"title":p.title,"summary":p.summary,"rights":p.rights,"source":p.source,"sha256":hash});
        if let Some(name) = filename {
            item["filename"] = json!(name);
        }
        let mut request = self
            .agent
            .post(format!("{}/api/items", self.origin))
            .header("Authorization", auth)
            .header("X-RW-Item", STANDARD.encode(item.to_string()));
        if let Some(path) = p.card {
            let (boundary, body) = card_form(&b, &path, &p.image)?;
            request = request.header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            );
            b = body;
        }
        let data = parse(request.send(b.as_slice()).map_err(io_error)?)?;
        Ok(Output {
            human: format!("Published {}", escape(display_ref(&data)?)),
            data,
        })
    }
    fn device(&self, action: &str, body: Value) -> Result<Reply> {
        self.agent
            .post(format!("{}/api/auth/device/{action}", self.origin))
            .send_json(body)
            .map_err(io_error)
    }
    fn finish(&self) -> Result<Output> {
        if !self.pending.try_exists()? {
            return Err(Error::new("NO_LOGIN", "Start with rw auth login.", 4));
        }
        let v: Value = serde_json::from_slice(&fs::read(&self.pending)?).map_err(|_| invalid())?;
        let mut reply=self.device("token",json!({"grant_type":"urn:ietf:params:oauth:grant-type:device_code","client_id":"rw","device_code":field(&v,"device_code")?}))?;
        let success = reply.status().is_success();
        let v: Value = reply
            .body_mut()
            .with_config()
            .limit(65536)
            .read_json()
            .map_err(|_| invalid())?;
        if !success {
            if matches!(
                v["error"].as_str(),
                Some("authorization_pending" | "slow_down")
            ) {
                return Err(Error::new(
                    "PENDING",
                    "Awaiting browser approval. Retry rw auth finish shortly.",
                    4,
                ));
            }
            return Err(Error::new(
                "AUTH_FAILED",
                "Approval failed or expired. Restart rw auth login.",
                4,
            ));
        }
        store(&self.creds, &json!({"token":field(&v,"access_token")?}))?;
        remove(&self.pending)?;
        self.status()
    }
    fn status(&self) -> Result<Output> {
        let data = parse(
            self.agent
                .get(format!("{}/api/me", self.origin))
                .header("Authorization", self.token()?)
                .call()
                .map_err(io_error)?,
        )?;
        Ok(Output {
            human: format!("Signed in as {}", escape(field(&data, "owner")?)),
            data,
        })
    }
    pub fn auth(&self, op: Auth, machine: bool) -> Result<Output> {
        match op {
            Auth::Status => self.status(),
            Auth::Finish => self.finish(),
            Auth::Logout => {
                if self.creds.try_exists()? {
                    parse(
                        self.agent
                            .post(format!("{}/api/auth/sign-out", self.origin))
                            .header("Origin", self.origin.as_str())
                            .header("Authorization", self.token()?)
                            .send_json(json!({}))
                            .map_err(io_error)?,
                    )?;
                    remove(&self.creds)?;
                }
                remove(&self.pending)?;
                Ok(Output {
                    human: "Signed out".into(),
                    data: json!({"signed_out":true}),
                })
            }
            Auth::Login => {
                let reply = parse(self.device("code", json!({"client_id":"rw"}))?)?;
                let code = field(&reply, "user_code")?;
                let url = self.endpoint("/device", &[("user_code", code)])?;
                let delay = reply["interval"].as_u64().unwrap_or(5).clamp(2, 30) + 1;
                store(
                    &self.pending,
                    &json!({"device_code":field(&reply,"device_code")?}),
                )?;
                if machine {
                    return Ok(Output {
                        human: String::new(),
                        data: json!({"user_code":code,"url":url,"interval":delay,"next":"rw auth finish --json"}),
                    });
                }
                eprintln!("Approve code {} in your browser\n{url}", escape(code));
                for _ in 0..(600 / delay) {
                    std::thread::sleep(Duration::from_secs(delay));
                    match self.finish() {
                        Err(e) if e.code == "PENDING" => continue,
                        r => return r,
                    }
                }
                Err(Error::new("AUTH_EXPIRED", "Approval timed out.", 4))
            }
        }
    }
}

// Only read explicitly named files. Never follow paths from a creator's Markdown.
fn card_form(file: &[u8], card: &Path, images: &[PathBuf]) -> Result<(String, Vec<u8>)> {
    fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
        let metadata = path.symlink_metadata()?;
        if !metadata.is_file() || metadata.len() > limit {
            return Err(Error::invalid(
                "Use a regular Markdown file up to 64 KiB and images up to 1 MiB.",
            ));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(limit + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(Error::invalid("Card attachment too large."));
        }
        Ok(bytes)
    }
    if images.len() > 6 {
        return Err(Error::invalid("Attach up to six card images."));
    }
    let markdown = read(card, 65536)?;
    let boundary = format!("rw-{}", &sha256(file)[..48]);
    let mut body = Vec::new();
    let mut part = |field: &str, name: &str, bytes: &[u8]| -> Result<()> {
        if name.contains(['"', '\\', '\r', '\n'])
            || bytes
                .windows(boundary.len())
                .any(|w| w == boundary.as_bytes())
        {
            return Err(Error::invalid(
                "Invalid attachment name or multipart delimiter.",
            ));
        }
        write!(
            body,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )?;
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
        Ok(())
    };
    part("file", "release", file)?;
    part("card", "README.md", &markdown)?;
    for path in images {
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(|| Error::invalid("Invalid image filename."))?;
        part("image", name, &read(path, 1024 * 1024)?)?;
    }
    write!(body, "--{boundary}--\r\n")?;
    Ok((boundary, body))
}

fn persist_bytes(p: &Path, b: &[u8]) -> Result<()> {
    if p.symlink_metadata().is_ok() {
        if !p.symlink_metadata()?.is_file()
            || p.metadata()?.len() != b.len() as u64
            || fs::read(p)? != b
        {
            return Err(Error::new(
                "OUTPUT_EXISTS",
                "Choose a new output file. Existing file preserved.",
                5,
            ));
        }
    } else {
        let parent = p
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut f = tempfile::NamedTempFile::new_in(parent)?;
        f.write_all(b)?;
        f.as_file().sync_all()?;
        f.persist_noclobber(p).map_err(|e| e.error)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_cannot_override_the_provider_or_digest() {
        let p = &reworld_gta6::native::HOMESTEAD;
        let item = json!({"ref":p.reference,"kind":"mod","game":"gta6","source":p.source,"size":p.size,"sha256":p.sha256,"rights":"reference-only"});
        assert!(provider(&item).unwrap().is_some());
        for key in ["game", "source", "size", "sha256", "rights", "kind", "ref"] {
            let mut changed = item.clone();
            changed[key] = json!("changed");
            assert!(provider(&changed).is_err());
        }
    }
}

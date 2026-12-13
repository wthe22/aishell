//! HTTP client builtins. The real implementation needs the `net` cargo feature (on by default);
//! without it, fetch() and download() exist but fail with a clear message.

use super::{Args, Builtin};
use crate::error::Res;
use crate::interp::Interp;
use crate::reg;
use crate::value::Value;

#[cfg(not(feature = "net"))]
mod imp {
    use super::*;

    fn unavailable(a: &Args) -> Res<Value> {
        a.fail("this build of balm has no network support (it was built without the `net` feature)")
    }
    pub fn fetch(_it: &mut Interp, a: &mut Args) -> Res<Value> {
        unavailable(a)
    }
    pub fn download(_it: &mut Interp, a: &mut Args) -> Res<Value> {
        unavailable(a)
    }
}

#[cfg(feature = "net")]
mod imp {
    use super::super::Opts;
    use super::*;
    use crate::error::{io_err, BalmError, Ctl};
    use indexmap::IndexMap;
    use std::io::Read;
    use std::time::{Duration, Instant};

    const USER_AGENT: &str = concat!("balm/", env!("CARGO_PKG_VERSION"));

    fn net_err(a: &Args, method: &str, url: &str, e: impl std::fmt::Display) -> Ctl {
        BalmError::new(format!("{}(): {} {} failed: {}", a.name, method, url, e)).kind("net").with("url", Value::str(url)).into()
    }

    /// The request method: the `method` option, or POST when there is a body, or GET.
    fn method_of(o: &Opts) -> Res<String> {
        let has_body = ["json", "form", "body"].iter().any(|k| o.get(k).is_some());
        Ok(o.str("method")?.map(|m| m.to_uppercase()).unwrap_or_else(|| if has_body { "POST" } else { "GET" }.to_string()))
    }

    /// Build and send a request from fetch()-style options. Returns the response even for 4xx/5xx.
    fn send(it: &Interp, a: &Args, url: &str, o: &Opts, overall_timeout: Option<f64>) -> Res<(String, ureq::Response)> {
        let mut builder = ureq::AgentBuilder::new().user_agent(USER_AGENT);
        let mut timeout = overall_timeout;
        if let Some(d) = it.deadline() {
            let left = d.saturating_duration_since(Instant::now()).as_secs_f64().max(0.001);
            timeout = Some(timeout.map_or(left, |t| t.min(left)));
        }
        builder = match timeout {
            Some(t) => builder.timeout(Duration::from_secs_f64(t.max(0.001))),
            None => builder.timeout_connect(Duration::from_secs(30)).timeout_read(Duration::from_secs(120)),
        };
        let agent = builder.build();

        let mut content_type: Option<&str> = None;
        let body: Option<Vec<u8>> = if let Some(j) = o.get("json") {
            content_type = Some("application/json");
            Some(
                crate::json::to_string(&j, None)
                    .map_err(|m| Ctl::from(BalmError::new(format!("{}(): {}", a.name, m)).kind("json")))?
                    .into_bytes(),
            )
        } else if let Some(form) = o.record("form")? {
            content_type = Some("application/x-www-form-urlencoded");
            let pairs: Vec<String> = form
                .borrow()
                .iter()
                .map(|(k, v)| format!("{}={}", super::super::data::url_encode(k), super::super::data::url_encode(&v.display())))
                .collect();
            Some(pairs.join("&").into_bytes())
        } else {
            o.get("body").map(|b| b.display().into_bytes())
        };
        let method = method_of(o)?;

        let mut req = agent.request(&method, url);
        if let Some(q) = o.record("query")? {
            for (k, v) in q.borrow().iter() {
                req = req.query(k, &v.display());
            }
        }
        let mut has_ct = false;
        if let Some(h) = o.record("headers")? {
            for (k, v) in h.borrow().iter() {
                if k.eq_ignore_ascii_case("content-type") {
                    has_ct = true;
                }
                req = req.set(k, &v.display());
            }
        }
        if let (Some(ct), false) = (content_type, has_ct) {
            req = req.set("Content-Type", ct);
        }
        let result = match body {
            Some(b) => req.send_bytes(&b),
            None => req.call(),
        };
        match result {
            Ok(r) => Ok((method, r)),
            Err(ureq::Error::Status(_, r)) => Ok((method, r)),
            Err(ureq::Error::Transport(t)) => {
                it.check_deadline()?;
                Err(net_err(a, &method, url, t))
            }
        }
    }

    fn http_error(a: &Args, method: &str, url: &str, status: u16, body: &str) -> Ctl {
        let mut snippet: String = body.trim().chars().take(300).collect();
        if body.trim().chars().count() > 300 {
            snippet.push_str("...");
        }
        let mut e = BalmError::new(format!("{}(): {} {} returned HTTP {}", a.name, method, url, status))
            .kind("http")
            .with("status", Value::Int(status as i64))
            .with("url", Value::str(url))
            .with("body", Value::str(body));
        e = if snippet.is_empty() {
            e.hint("pass {check: false} to get the response record instead of an error")
        } else {
            e.hint(format!("response body: {}\npass {{check: false}} to get the response record instead of an error", snippet))
        };
        e.into()
    }

    pub fn fetch(it: &mut Interp, a: &mut Args) -> Res<Value> {
        a.arity(1, 2)?;
        let url = a.str(0)?;
        let o = a.opts(1, &["method", "headers", "query", "timeout", "check", "json", "form", "body"])?;
        let timeout = o.num("timeout")?.unwrap_or(30.0);
        // A dry run reads (GET, HEAD) but sends nothing that asks a server to change something.
        let asked = method_of(&o)?;
        if asked != "GET" && asked != "HEAD" && crate::dry::skip(|| format!("send {} {}", asked, url)) {
            let mut m = IndexMap::new();
            m.insert("status".to_string(), Value::Int(200));
            m.insert("ok".to_string(), Value::Bool(true));
            m.insert("headers".to_string(), Value::record(IndexMap::new()));
            m.insert("body".to_string(), Value::str(""));
            m.insert("json".to_string(), Value::Null);
            return Ok(Value::record(m));
        }
        let (method, resp) = send(it, a, &url, &o, Some(timeout))?;
        let status = resp.status();
        let mut headers = IndexMap::new();
        for name in resp.headers_names() {
            if let Some(val) = resp.header(&name) {
                headers.insert(name.to_lowercase(), Value::str(val));
            }
        }
        let is_json = resp.content_type().to_lowercase().contains("json");
        let mut buf = Vec::new();
        resp.into_reader().read_to_end(&mut buf).map_err(|e| net_err(a, &method, &url, e))?;
        let text = String::from_utf8_lossy(&buf).to_string();
        if o.bool("check", true)? && status >= 400 {
            return Err(http_error(a, &method, &url, status, &text));
        }
        let json = if is_json { crate::json::parse(&text).unwrap_or(Value::Null) } else { Value::Null };
        let mut m = IndexMap::new();
        m.insert("status".to_string(), Value::Int(status as i64));
        m.insert("ok".to_string(), Value::Bool((200..300).contains(&status)));
        m.insert("headers".to_string(), Value::record(headers));
        m.insert("body".to_string(), Value::str(text));
        m.insert("json".to_string(), json);
        Ok(Value::record(m))
    }

    pub fn download(it: &mut Interp, a: &mut Args) -> Res<Value> {
        a.arity(2, 3)?;
        let url = a.str(0)?;
        let path = a.str(1)?;
        let o = a.opts(2, &["headers", "timeout"])?;
        if crate::dry::skip(|| format!("download {} -> {}", url, crate::dry::path(&path))) {
            crate::vfs::made_file(&path, crate::vfs::FROM_THE_NET);
            return Ok(Value::Str(path));
        }
        let (method, resp) = send(it, a, &url, &o, o.num("timeout")?)?;
        let status = resp.status();
        if status >= 400 {
            let mut buf = Vec::new();
            let _ = resp.into_reader().take(4096).read_to_end(&mut buf);
            return Err(http_error(a, &method, &url, status, &String::from_utf8_lossy(&buf)));
        }
        if let Some(parent) = std::path::Path::new(&*path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| io_err("create directory", &parent.to_string_lossy(), e))?;
            }
        }
        let mut file = std::fs::File::create(&*path).map_err(|e| io_err("write", &path, e))?;
        std::io::copy(&mut resp.into_reader(), &mut file).map_err(|e| net_err(a, &method, &url, e))?;
        Ok(Value::Str(path))
    }
}

pub fn register(v: &mut Vec<Builtin>) {
    reg!(v, "net", "fetch", "fetch(url, options?) -> {status, ok, headers, body, json}",
        "Make an HTTP request (GET by default, POST when a body is given). Fails on network errors and on\nHTTP status 400 and above, unless {check: false}. Follows redirects.\nOptions: method, headers (record), query (record), timeout (seconds, default 30), check,\nand one body: json (any value), form (record), or body (text).\nResult: `body` is the response text; `json` is the parsed body when the server says it is JSON (else null);\n`headers` has lowercase names.\n  let repo = fetch(\"https://api.github.com/repos/rust-lang/rust\").json\n  fetch(url, {json: {name: \"x\"}, headers: {Authorization: \"Bearer {env.TOKEN}\"}})\n  let r = fetch(url, {check: false})\n  if r.status == 404 { ... }",
        |it, a| imp::fetch(it, a));
    reg!(v, "net", "download", "download(url, path, options?) -> path",
        "Download a URL to a file (streamed, so large files are fine). Parent directories are created.\nFails on network errors and HTTP status 400 and above. Options: headers (record), timeout (seconds, for the whole download).\n  download(\"https://example.com/tool.zip\", \"vendor/tool.zip\")",
        |it, a| imp::download(it, a));
}

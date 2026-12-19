//! Fetch a reviewed compressed byte range or a hosted member. Never follow
//! arbitrary URLs from the registry or silently accept a whole ZIP response.
use super::super::{Archive, Reply};
use super::*;
use std::time::Duration;

fn unavailable() -> Error {
    Error::new(
        "MEMBER_UNAVAILABLE",
        "No verified partial download available. Use --archive with the original package, or explicitly download the full release first.",
        6,
    )
}

impl Member {
    fn verify(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        if self.size != bytes.len() as u64 || sha256(&bytes) != self.sha256 {
            return Err(Error::mismatch("Member"));
        }
        Ok(bytes)
    }

    fn unpack(&self, bytes: &[u8], method: u64) -> Result<Vec<u8>> {
        let data = match method {
            0 => bytes.to_vec(),
            8 => bounded(flate2::read::DeflateDecoder::new(bytes), self.size)?,
            _ => return Err(bad_archive()),
        };
        self.verify(data)
    }
}

fn range_bytes(mut reply: Reply, start: u64, end: u64, total: u64) -> Result<Vec<u8>> {
    if reply.status() != 206
        || reply
            .headers()
            .get("content-range")
            .and_then(|h| h.to_str().ok())
            != Some(format!("bytes {start}-{}/{total}", end - 1).as_str())
        || reply.headers().contains_key("content-encoding")
    {
        return Err(unavailable());
    }
    bounded(reply.body_mut().as_reader(), end - start)
}

impl Client {
    fn provider_range(
        &self,
        provider: Archive<'_>,
        url: &mut String,
        start: u64,
        end: u64,
    ) -> Result<Vec<u8>> {
        let fetch = |target: &str| {
            self.agent
                .get(target)
                .header("Range", format!("bytes={start}-{}", end - 1))
                .header("Accept-Encoding", "identity")
                .config()
                .timeout_global(Some(Duration::from_secs(600)))
                .build()
                .call()
                .map_err(|_| unavailable())
        };
        let mut reply = fetch(url)?;
        if reply.status().is_redirection() && *url == provider.archive {
            let location = reply
                .headers()
                .get("location")
                .and_then(|s| s.to_str().ok())
                .filter(|s| provider.allows_redirect(s))
                .ok_or_else(unavailable)?;
            *url = location.to_owned();
            reply = fetch(url)?;
        }
        range_bytes(reply, start, end, provider.size)
    }

    fn hosted_member(&self, reference: &str, package: &str, m: &Member) -> Result<Vec<u8>> {
        let url = self.endpoint(
            "/api/member",
            &[("ref", reference), ("file", package), ("path", &m.path)],
        )?;
        let mut reply = self
            .agent
            .get(url)
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(io_error)?;
        if reply.status() != 200 {
            return Err(unavailable());
        }
        m.verify(bounded(reply.body_mut().as_reader(), m.size)?)
    }
}

impl Artifact {
    fn manifest_digest(&self) -> Result<String> {
        let mut entries: Vec<_> = self
            .entries
            .iter()
            .map(|m| (&m.path, m.size, &m.sha256, m.span))
            .collect();
        entries.sort_by_key(|e| e.0);
        Ok(sha256(
            &serde_json::to_vec(&entries).map_err(|_| invalid())?,
        ))
    }

    fn verify_map(&self) -> Result<()> {
        let pins: BTreeMap<String, String> =
            serde_json::from_str(include_str!("zip-pins.json")).map_err(|_| invalid())?;
        let pin = pins.get(&self.sha256).ok_or_else(unavailable)?;
        if self.manifest_digest()? != *pin {
            return Err(Error::mismatch("Provider member index"));
        }
        Ok(())
    }

    pub(super) fn transfer(
        &self,
        client: &Client,
        item: &Value,
        path: &str,
        text: bool,
    ) -> Result<Transfer> {
        let wanted = self.wanted(path, text)?;
        let provider = providers::provider(item)?;
        if provider.is_some() {
            match self.format.as_str() {
                "zip" => self.verify_map()?,
                "rar" | "tar.gz" if providers::mirrored(item)? => self.verify_map()?,
                "plain"
                    if self.entries.len() == 1
                        && self.entries[0].sha256 == self.sha256
                        && self.entries[0].size == self.size => {}
                _ => return Err(unavailable()),
            }
        } else if self.storage.as_deref() != Some("individual") {
            return Err(unavailable());
        }
        // Authenticate the member map even when transferring hosted bytes.
        let provider = if providers::mirrored(item)? {
            if self.storage.as_deref() != Some("individual") {
                return Err(invalid());
            }
            None
        } else {
            provider
        };
        let mut data = BTreeMap::new();
        let mut transferred = 0;
        let mut ranges = vec![];
        for (name, m) in wanted {
            let cached = home()?.join("library").join(&m.sha256);
            if cached.try_exists()? {
                let meta = cached.symlink_metadata()?;
                if !meta.is_file() || meta.len() != m.size {
                    return Err(Error::mismatch("Cached member"));
                }
                data.insert(name, m.verify(bounded(fs::File::open(cached)?, m.size)?)?);
            } else if provider.is_none() {
                let b = client.hosted_member(field(item, "ref")?, &self.name, m)?;
                transferred += m.size;
                data.insert(name, b);
            } else if self.format == "plain" {
                data.insert(name, m.verify(client.bytes(item)?)?);
                transferred += m.size;
            } else {
                let [start, len, method] = m.span.ok_or_else(bad_archive)?;
                let end = start
                    .checked_add(len)
                    .filter(|end| *end <= self.size)
                    .ok_or_else(bad_archive)?;
                if len == 0 {
                    data.insert(name, m.unpack(&[], method)?);
                } else {
                    ranges.push((start, end, method, m));
                }
            }
        }
        if let Some(p) = provider {
            let mut url = p.archive.to_owned();
            ranges.sort_by_key(|r| r.0);
            let mut group = ranges.as_slice();
            // Coalesce nearby entries so folders of tiny files need few requests.
            while let Some(&(start, mut end, _, _)) = group.first() {
                let mut n = 1;
                while let Some(&(next, last, _, _)) = group.get(n) {
                    if next < end || next - end > 4096 || last - start > 8 * 1024 * 1024 {
                        break;
                    }
                    end = last;
                    n += 1;
                }
                let b = client.provider_range(p, &mut url, start, end)?;
                transferred += end - start;
                for &(s, e, method, m) in &group[..n] {
                    data.insert(
                        m.path.clone(),
                        m.unpack(&b[(s - start) as usize..(e - start) as usize], method)?,
                    );
                }
                group = &group[n..];
            }
        }
        Ok(Transfer {
            data,
            bytes: transferred,
            source: if transferred == 0 {
                "cache"
            } else if provider.is_none() {
                "individual"
            } else if self.format == "plain" {
                "provider"
            } else {
                "provider-range"
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener};
    fn response(code: &str, range: &str) -> Reply {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let message = format!(
            "HTTP/1.1 {code}\r\nContent-Range: {range}\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc"
        );
        let sender = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut input = [0u8; 1024];
            let _ = socket.read(&mut input).unwrap();
            socket.write_all(message.as_bytes()).unwrap();
        });
        let result = ureq::get(format!("http://{addr}")).call().unwrap();
        sender.join().unwrap();
        result
    }
    #[test]
    fn require_precise_partial_response() {
        assert_eq!(
            range_bytes(response("206 Partial Content", "bytes 2-4/10"), 2, 5, 10).unwrap(),
            b"abc"
        );
        assert!(range_bytes(response("200 OK", "bytes 2-4/10"), 2, 5, 10).is_err());
        assert!(range_bytes(response("206 Partial Content", "bytes 1-3/10"), 2, 5, 10).is_err());
        assert!(range_bytes(response("206 Partial Content", "bytes 2-4/11"), 2, 5, 10).is_err());
    }
    #[test]
    fn verify_partial_data_before_return() {
        let m = Member {
            path: "a".into(),
            size: 3,
            sha256: sha256(b"abc"),
            span: Some([10, 3, 0]),
        };
        assert_eq!(m.unpack(b"abc", 0).unwrap(), b"abc");
        assert!(m.unpack(b"def", 0).is_err());
        assert!(m.unpack(b"abc", 99).is_err());
        let mut a = Artifact {
            name: "zip".into(),
            format: "zip".into(),
            size: 20,
            sha256: sha256(b""),
            entries: vec![m],
            storage: None,
        };
        let pin = a.manifest_digest().unwrap();
        a.entries[0].span = Some([11, 3, 0]);
        assert_ne!(a.manifest_digest().unwrap(), pin);
        assert!(a.verify_map().is_err());
    }
}

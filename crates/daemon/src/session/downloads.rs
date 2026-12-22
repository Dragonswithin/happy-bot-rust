//! Credential-free downloads of fixed public assets. The caller supplies a
//! trusted digest and size. Never execute downloaded model or vocabulary code.
//! `public_client` is also lent to `search::searxng` for its update check and
//! unpinned source updates, which rely on HTTPS and a size cap instead.
use super::{
    Session,
    api::{Fault, Result},
    network, store,
};
use std::{path::Path, time::Duration};

pub(super) async fn verified(
    s: &Session,
    url: &str,
    path: &Path,
    size: usize,
    sha: &str,
) -> Result<Vec<u8>> {
    if path.is_symlink() {
        return Err(store::storage());
    }
    if let Ok(Some(bytes)) = store::bytes(path, size as u64)
        && bytes.len() == size
        && store::hash(&bytes) == sha
    {
        return Ok(bytes);
    }
    if s.settings().value.agent.local_only {
        return Err(Fault::denied(
            "This feature needs a download. Choose an installed model or allow downloads in Privacy.",
        ));
    }
    if !url.starts_with("https://") || sha.len() != 64 || size > 128 * 1024 * 1024 {
        return Err(Fault::invalid("Invalid download description."));
    }
    let client = public_client(Duration::from_secs(240))?;
    let response = client.get(url).send().await.map_err(network::unreachable)?;
    let bytes = network::read(response, size).await?;
    if bytes.len() != size || store::hash(&bytes) != sha {
        return Err(Fault::failed(
            "The download did not match its expected size and checksum.",
        ));
    }
    store::replace(path, &bytes)?;
    Ok(bytes)
}

/// HTTPS-only client without proxies. Redirects may stay on the public
/// model and source hosts only.
pub(super) fn public_client(timeout: Duration) -> Result<reqwest::Client> {
    let redirect = reqwest::redirect::Policy::custom(|attempt| {
        let target = attempt.url();
        if attempt.previous().len() >= 6
            || target.scheme() != "https"
            || !target.username().is_empty()
            || target.password().is_some()
            || !target.domain().is_some_and(|h| {
                h == "huggingface.co"
                    || h.ends_with(".huggingface.co")
                    || h.ends_with(".hf.co")
                    || h == "github.com"
                    || h == "codeload.github.com"
                    || h == "api.github.com"
                    || h.ends_with(".githubusercontent.com")
            })
        {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(redirect)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(120))
        .timeout(timeout)
        .build()
        .map_err(network::unreachable)?;
    Ok(client)
}

use super::jobs::Work;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// Stream through a private temporary file. Only a complete, independently
/// pinned asset can be published, and it can never replace a previous copy.
pub(super) async fn asset(
    s: &Session,
    job: &Work,
    url: &str,
    path: &Path,
    size: u64,
    sha: &str,
    message: &str,
) -> Result<()> {
    let disabled = || Fault::denied("Downloads are disabled by Local Only.");
    if s.settings().value.agent.local_only {
        return Err(disabled());
    }
    if !url.starts_with("https://")
        || sha.len() != 64
        || size == 0
        || path.exists()
        || path.is_symlink()
    {
        return Err(Fault::invalid(
            "Check the download description and destination.",
        ));
    }
    job.progress(message, 0, size)?;
    let parent = path.parent().ok_or_else(store::storage)?;
    store::mkdir(parent).map_err(|_| store::storage())?;
    let temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| store::storage())?;
    let mut file = tokio::fs::File::from_std(temp.reopen().map_err(|_| store::storage())?);
    let mut hasher = Sha256::new();
    let mut read = 0u64;
    let mismatch = || {
        Fault::failed(
            "The file failed the expected size or SHA-256 check. The previous installation was kept.",
        )
    };
    job.until_stop(async {
        let mut reply = public_client(Duration::from_secs(6 * 3600))?
            .get(url)
            .send()
            .await
            .map_err(network::unreachable)?;
        if !reply.status().is_success() {
            return Err(network::status(reply.status()));
        }
        if reply.content_length().is_some_and(|n| n != size) {
            return Err(mismatch());
        }
        let mut report = std::time::Instant::now();
        while let Some(chunk) = reply.chunk().await.map_err(network::unreachable)? {
            if chunk.len() as u64 > size - read {
                return Err(mismatch());
            }
            if s.settings().value.agent.local_only {
                return Err(disabled());
            }
            file.write_all(&chunk).await.map_err(|_| store::storage())?;
            hasher.update(&chunk);
            read += chunk.len() as u64;
            if report.elapsed() >= Duration::from_millis(200) || read == size {
                job.progress(message, read, size)?;
                report = std::time::Instant::now();
            }
        }
        file.sync_all().await.map_err(|_| store::storage())?;
        if read != size || store::hex(&hasher.finalize()) != sha {
            return Err(mismatch());
        }
        Ok(())
    })
    .await?;
    job.check()?;
    temp.persist_noclobber(path).map_err(|_| store::storage())?;
    Ok(())
}

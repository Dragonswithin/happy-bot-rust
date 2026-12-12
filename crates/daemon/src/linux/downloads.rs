//! Credential-free downloads of fixed public assets. The caller supplies a
//! trusted digest and size. Never execute downloaded model or vocabulary code.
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
        .timeout(Duration::from_secs(240))
        .build()
        .map_err(network::unreachable)?;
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

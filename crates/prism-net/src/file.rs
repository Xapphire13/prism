//! Reading `file:` URLs.

use crate::fetch::ProgressState;
use crate::{Config, ContentType, NetError, Request, Response};

/// Reads the file `request.url` names, guessing its type from its extension.
pub(crate) async fn fetch(
    config: &Config,
    request: &Request,
    progress: &ProgressState,
) -> Result<Response, NetError> {
    let url = &request.url;
    let path = url
        .to_file_path()
        .map_err(|()| NetError::Io(format!("{url} isn't a local file")))?;
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|err| NetError::from_io(&err))?;
    if metadata.is_dir() {
        return Err(NetError::Io(format!("{} is a folder", path.display())));
    }
    if metadata.len() > config.max_body {
        return Err(NetError::BodyTooLarge);
    }
    progress.set(0, Some(metadata.len()));
    let body = tokio::fs::read(&path)
        .await
        .map_err(|err| NetError::from_io(&err))?;
    if body.len() as u64 > config.max_body {
        return Err(NetError::BodyTooLarge);
    }
    progress.set(body.len() as u64, Some(body.len() as u64));
    Ok(Response {
        url: url.clone(),
        redirects: Vec::new(),
        status: 200,
        status_text: "OK".to_owned(),
        headers: Vec::new(),
        content_type: ContentType::from_extension(&path),
        body,
    })
}

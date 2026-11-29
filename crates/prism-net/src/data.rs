//! Decoding `data:` URLs.

use data_url::DataUrl;

use crate::fetch::ProgressState;
use crate::{Config, ContentType, NetError, Request, Response};

/// Decodes the resource a `data:` URL holds.
pub(crate) fn fetch(
    config: &Config,
    request: &Request,
    progress: &ProgressState,
) -> Result<Response, NetError> {
    let url = &request.url;
    let data =
        DataUrl::process(url.as_str()).map_err(|err| NetError::BadDataUrl(format!("{err:?}")))?;
    let mime = data.mime_type();
    let content_type = ContentType {
        essence: format!("{}/{}", mime.type_, mime.subtype).to_ascii_lowercase(),
        charset: mime.get_parameter("charset").map(str::to_owned),
    };
    let (body, _fragment) = data
        .decode_to_vec()
        .map_err(|err| NetError::BadDataUrl(format!("{err:?}")))?;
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
        content_type: Some(content_type),
        body,
    })
}

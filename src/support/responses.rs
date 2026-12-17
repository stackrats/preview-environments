use laravel::http::client::Response;
use laravel::time::ToSpan;
use laravel::workflow;

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("{0} is busy, so this will try again shortly")]
    Busy(&'static str),
    #[error("{provider} refused the request: {message}")]
    Refused { provider: &'static str, message: String },
    #[error("{provider} had a problem (HTTP {status}), so this will try again")]
    Unavailable { provider: &'static str, status: u16 },
}

pub fn checked(provider: &'static str, response: Response) -> laravel::Result<Response> {
    let status = response.status().as_u16();

    if (200..300).contains(&status) {
        return Ok(response);
    }

    if is_rate_limited(&response) {
        return Err(workflow::retry_after(
            retry_delay(&response).seconds(),
            ProviderError::Busy(provider),
        ));
    }

    if (400..500).contains(&status) {
        return Err(workflow::fatal(ProviderError::Refused {
            provider,
            message: message(&response),
        }));
    }

    Err(ProviderError::Unavailable { provider, status }.into())
}

fn is_rate_limited(response: &Response) -> bool {
    response.status() == 429
        || (response.status() == 403
            && (response.header("retry-after").is_some() || response.header("x-ratelimit-remaining") == Some("0")))
}

fn retry_delay(response: &Response) -> i64 {
    let seconds = response
        .header("retry-after")
        .and_then(|value| value.trim().parse::<i64>().ok())
        .or_else(|| {
            let reset: i64 = response.header("x-ratelimit-reset")?.trim().parse().ok()?;

            Some(reset - laravel::now().timestamp().as_second())
        })
        .unwrap_or(30);

    seconds.clamp(5, 3600)
}

fn message(response: &Response) -> String {
    let Ok(body) = response.json::<serde_json::Value>() else {
        return response.text().chars().take(300).collect();
    };

    let message = body["message"].as_str().unwrap_or("no reason given").to_owned();
    let detail = body["errors"]
        .as_object()
        .and_then(|errors| errors.values().next())
        .and_then(|first| first.get(0).or(Some(first)))
        .and_then(|first| {
            first
                .as_str()
                .map(str::to_owned)
                .or_else(|| first.get("message")?.as_str().map(str::to_owned))
        });

    match detail {
        Some(detail) if detail != message => format!("{message} ({detail})"),
        _ => message,
    }
}

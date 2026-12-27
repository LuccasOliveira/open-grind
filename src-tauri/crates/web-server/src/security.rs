use std::net::{IpAddr, ToSocketAddrs};
use url::Url;

/// Validates that a REST bridge path is a relative API path (not an absolute URL or protocol-relative URL).
pub fn validate_rest_path(path: &str) -> Result<(), String> {
	if !path.starts_with('/') || path.starts_with("//") {
		return Err(format!("Invalid REST path: {path}"));
	}
	if path.contains("://") {
		return Err(format!("REST path must not contain a scheme: {path}"));
	}
	Ok(())
}

/// Returns true if an IP address is loopback, private, link-local, or unspecified.
fn is_disallowed_ip(ip: IpAddr) -> bool {
	match ip {
		IpAddr::V4(v4) => {
			v4.is_loopback()
				|| v4.is_private()
				|| v4.is_link_local()
				|| v4.is_unspecified()
				|| v4.is_broadcast()
		}
		IpAddr::V6(v6) => {
			v6.is_loopback()
				|| v6.is_unspecified()
				|| v6.is_unique_local()
				|| v6.is_unicast_link_local()
		}
	}
}

/// Validates that an external URL is HTTPS and does not resolve to a private/loopback address (SSRF guard).
pub fn validate_external_https_url(raw: &str) -> Result<Url, String> {
	let parsed = Url::parse(raw).map_err(|e| format!("Invalid URL: {e}"))?;
	if parsed.scheme() != "https" {
		return Err("Only https:// URLs are allowed".to_owned());
	}
	if !parsed.username().is_empty() || parsed.password().is_some() {
		return Err("URL userinfo is not allowed".to_owned());
	}
	let host = parsed
		.host_str()
		.ok_or_else(|| "URL has no host".to_owned())?;
	if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") {
		return Err("Localhost URLs are not allowed".to_owned());
	}
	if let Ok(ip) = host.parse::<IpAddr>() {
		if is_disallowed_ip(ip) {
			return Err("Private or loopback IP addresses are not allowed".to_owned());
		}
		return Ok(parsed);
	}
	let port = parsed.port_or_known_default().unwrap_or(443);
	let addrs = (host, port)
		.to_socket_addrs()
		.map_err(|e| format!("Failed to resolve host: {e}"))?;
	let mut any = false;
	for addr in addrs {
		any = true;
		if is_disallowed_ip(addr.ip()) {
			return Err("Resolved IP is private or loopback".to_owned());
		}
	}
	if !any {
		return Err("Host resolved to no addresses".to_owned());
	}
	Ok(parsed)
}

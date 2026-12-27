/**
 * Web Shim for `@tauri-apps/api/core`.
 * Routes Tauri IPC `invoke()` calls to the self-hosted Rust web server (`/api/invoke/<cmd>`).
 */

export class Channel<T = unknown> {
	onmessage: (response: T) => void = () => {};
}

export async function addPluginListener(
	_plugin: string,
	_event: string,
	_cb: (payload: unknown) => void,
) {
	return { unregister: async () => {} };
}

function authHeaders(): Record<string, string> {
	try {
		const token = globalThis.localStorage?.getItem("open_grind_web_token");
		if (token) return { Authorization: `Bearer ${token}` };
	} catch {
		// Ignore storage access errors
	}
	return {};
}

export async function invoke<T = unknown>(
	cmd: string,
	args?: Record<string, unknown>,
): Promise<T> {
	const response = await fetch(`/api/invoke/${encodeURIComponent(cmd)}`, {
		method: "POST",
		credentials: "same-origin",
		headers: {
			"Content-Type": "application/json",
			...authHeaders(),
		},
		body: JSON.stringify(args ?? {}),
	});

	if (!response.ok) {
		const contentType = response.headers.get("content-type") ?? "";
		if (contentType.includes("application/json")) {
			const errBody = await response.json();
			throw errBody;
		}
		throw {
			kind: "Http",
			message: `Web backend returned ${response.status}: ${await response.text()}`,
		};
	}

	const contentType = response.headers.get("content-type") ?? "";
	if (contentType.includes("application/octet-stream")) {
		return (await response.arrayBuffer()) as T;
	}
	if (response.status === 204 || contentType === "") {
		return undefined as T;
	}
	return (await response.json()) as T;
}

export function convertFileSrc(filePath: string, protocol = "asset"): string {
	if (protocol === "ogmedia") {
		const clean = filePath.replace(/^\/+/, "");
		return `/media/${clean}`;
	}
	return filePath;
}

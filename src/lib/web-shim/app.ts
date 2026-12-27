/**
 * Web Shim for `@tauri-apps/api/app`.
 */
export async function getVersion(): Promise<string> {
	return "0.1.0-web";
}

export async function getName(): Promise<string> {
	return "Open Grind Web";
}

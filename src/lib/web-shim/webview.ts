/**
 * Web Shim for `@tauri-apps/api/webview`.
 */
export function getCurrentWebview() {
	return {
		label: "main",
		async onDragDropEvent(
			_cb: (event: { payload: unknown }) => void,
		): Promise<() => void> {
			return () => {};
		},
	};
}

/**
 * Web Shim for `@tauri-apps/api/window`.
 */
export function getCurrentWindow() {
	return {
		label: "main",
		async isFocused(): Promise<boolean> {
			return typeof document !== "undefined" ? document.hasFocus() : true;
		},
		async setTitle(title: string): Promise<void> {
			if (typeof document !== "undefined") {
				document.title = title;
			}
		},
		async onFocusChanged(
			cb: (event: { payload: boolean }) => void,
		): Promise<() => void> {
			if (typeof window === "undefined") return () => {};
			const onFocus = () => cb({ payload: true });
			const onBlur = () => cb({ payload: false });
			window.addEventListener("focus", onFocus);
			window.addEventListener("blur", onBlur);
			return () => {
				window.removeEventListener("focus", onFocus);
				window.removeEventListener("blur", onBlur);
			};
		},
		async show(): Promise<void> {},
		async setFocus(): Promise<void> {},
		async unminimize(): Promise<void> {},
	};
}

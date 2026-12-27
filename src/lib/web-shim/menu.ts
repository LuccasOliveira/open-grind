/**
 * Web Shim for `@tauri-apps/api/menu`.
 */
export class Menu {
	static async default() {
		return new Menu();
	}
	static async new(_opts?: unknown) {
		return new Menu();
	}
	async setAsAppMenu() {
		return null;
	}
	async items() {
		return [];
	}
}

export class Submenu {
	static async new(_opts?: unknown) {
		return new Submenu();
	}
	async setText(_text: string) {}
}

export class PredefinedMenuItem {
	static async new(_opts?: unknown) {
		return new PredefinedMenuItem();
	}
	async setText(_text: string) {}
}

/**
 * Web Shims for Tauri plugins (`clipboard-manager`, `os`, `opener`, `dialog`, `geolocation`).
 */

// --- clipboard-manager ---
export async function writeText(text: string): Promise<void> {
	await navigator.clipboard?.writeText(text);
}

export async function readText(): Promise<string> {
	return (await navigator.clipboard?.readText()) ?? "";
}

// --- os ---
export function platform(): string {
	return "linux";
}

export function type(): string {
	return "linux";
}

export function arch(): string {
	return "x86_64";
}

export function version(): string {
	return "web";
}

export async function locale(): Promise<string | null> {
	return typeof navigator !== "undefined" ? navigator.language : "en-US";
}

// --- opener ---
export async function openUrl(url: string | URL): Promise<void> {
	window.open(String(url), "_blank", "noopener,noreferrer");
}

// --- dialog ---
export async function open(_options?: unknown): Promise<string | string[] | null> {
	return null;
}

// --- geolocation ---
export async function checkPermissions() {
	return { location: "granted", coarseLocation: "granted" };
}

export async function requestPermissions() {
	return { location: "granted", coarseLocation: "granted" };
}

export async function getCurrentPosition(options?: PositionOptions) {
	return new Promise((resolve, reject) => {
		navigator.geolocation.getCurrentPosition(
			(pos) =>
				resolve({
					coords: {
						latitude: pos.coords.latitude,
						longitude: pos.coords.longitude,
						accuracy: pos.coords.accuracy,
						altitude: pos.coords.altitude,
						altitudeAccuracy: pos.coords.altitudeAccuracy,
						heading: pos.coords.heading,
						speed: pos.coords.speed,
					},
					timestamp: pos.timestamp,
				}),
			reject,
			options,
		);
	});
}

export async function watchPosition(
	options: PositionOptions,
	cb: (position: unknown, err?: unknown) => void,
): Promise<number> {
	return navigator.geolocation.watchPosition(
		(pos) =>
			cb({
				coords: {
					latitude: pos.coords.latitude,
					longitude: pos.coords.longitude,
					accuracy: pos.coords.accuracy,
					altitude: pos.coords.altitude,
					altitudeAccuracy: pos.coords.altitudeAccuracy,
					heading: pos.coords.heading,
					speed: pos.coords.speed,
				},
				timestamp: pos.timestamp,
			}),
		(err) => cb(null, err),
		options,
	);
}

export async function clearWatch(id: number): Promise<void> {
	navigator.geolocation.clearWatch(id);
}

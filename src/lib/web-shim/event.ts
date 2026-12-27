/**
 * Web Shim for `@tauri-apps/api/event`.
 * Receives backend events over a single WebSocket (`/api/events`).
 */

export type UnlistenFn = () => void;
export type Event<T> = { event: string; id: number; payload: T };
export type EventCallback<T> = (event: Event<T>) => void;

const listeners = new Map<string, Set<EventCallback<unknown>>>();
let socket: WebSocket | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
let nextEventId = 1;

function ensureSocket(): void {
	if (typeof window === "undefined") return;
	if (
		socket &&
		(socket.readyState === WebSocket.OPEN ||
			socket.readyState === WebSocket.CONNECTING)
	) {
		return;
	}

	const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
	let url = `${proto}//${window.location.host}/api/events`;
	try {
		const token = globalThis.localStorage?.getItem("open_grind_web_token");
		if (token) {
			url += `?token=${encodeURIComponent(token)}`;
		}
	} catch {
		// Ignore storage errors
	}

	socket = new WebSocket(url);
	socket.onmessage = (msg) => {
		try {
			const data = JSON.parse(String(msg.data)) as {
				event?: string;
				payload?: unknown;
			};
			if (!data.event) return;
			const handlers = listeners.get(data.event);
			if (!handlers) return;
			const evt: Event<unknown> = {
				event: data.event,
				id: nextEventId++,
				payload: data.payload,
			};
			for (const cb of handlers) {
				cb(evt);
			}
		} catch {
			// Ignore malformed event frames
		}
	};

	socket.onclose = () => {
		socket = null;
		if (listeners.size > 0 && reconnectTimer === null) {
			reconnectTimer = setTimeout(() => {
				reconnectTimer = null;
				ensureSocket();
			}, 2000);
		}
	};
}

export async function listen<T>(
	event: string,
	handler: EventCallback<T>,
): Promise<UnlistenFn> {
	let set = listeners.get(event);
	if (!set) {
		set = new Set();
		listeners.set(event, set);
	}
	const cb = handler as EventCallback<unknown>;
	set.add(cb);
	ensureSocket();

	return () => {
		const current = listeners.get(event);
		if (!current) return;
		current.delete(cb);
		if (current.size === 0) {
			listeners.delete(event);
		}
	};
}

export async function once<T>(
	event: string,
	handler: EventCallback<T>,
): Promise<UnlistenFn> {
	let unlisten: UnlistenFn = () => {};
	unlisten = await listen<T>(event, (evt) => {
		unlisten();
		handler(evt);
	});
	return unlisten;
}

export async function emit(_event: string, _payload?: unknown): Promise<void> {}

export interface Page {
	readonly visibilityState: DocumentVisibilityState;
	addEventListener(type: 'visibilitychange', listener: () => void): void;
	removeEventListener(type: 'visibilitychange', listener: () => void): void;
}

export interface Polling {
	every: number;
	load: () => Promise<void>;
	onFailure: (err: unknown) => void;
	paused?: () => boolean;
}

export function poll(options: Polling, page: Page = document): () => void {
	let running = false;
	let failing = false;
	let stopped = false;

	async function tick() {
		if (stopped || running || page.visibilityState !== 'visible' || options.paused?.()) return;
		running = true;
		try {
			await options.load();
			failing = false;
		} catch (err) {
			if (!failing) options.onFailure(err);
			failing = true;
		} finally {
			running = false;
		}
	}

	const timer = setInterval(() => void tick(), options.every);
	const onVisible = () => void tick();
	page.addEventListener('visibilitychange', onVisible);

	return () => {
		stopped = true;
		clearInterval(timer);
		page.removeEventListener('visibilitychange', onVisible);
	};
}

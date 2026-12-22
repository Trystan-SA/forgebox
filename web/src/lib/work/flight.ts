import { prefersReducedMotion } from '#lib/work/motion';

export const FLIGHT_MS = 600;

const STALE_MS = 1000;

export interface Box {
	left: number;
	top: number;
	width: number;
	height: number;
}

export function flightFrames(from: Box, to: Box) {
	return [from, to].map((box) => ({
		left: `${box.left}px`,
		top: `${box.top}px`,
		width: `${box.width}px`,
		height: `${box.height}px`
	}));
}

export function departures(clock: () => number) {
	const gone = new Map<string, { box: Box; at: number }>();
	return {
		leave(id: string, box: Box) {
			if (box.width > 0) gone.set(id, { box, at: clock() });
		},
		take(id: string): Box | null {
			const left = gone.get(id);
			gone.delete(id);
			return left && clock() - left.at < STALE_MS ? left.box : null;
		}
	};
}

const left = departures(() => Date.now());

function fly(element: HTMLElement, from: Box) {
	const ghost = element.cloneNode(true) as HTMLElement;
	ghost.setAttribute('aria-hidden', 'true');
	ghost.inert = true;
	Object.assign(ghost.style, { position: 'fixed', margin: '0', zIndex: '50', overflow: 'hidden' });
	document.body.appendChild(ghost);
	element.style.visibility = 'hidden';
	const land = () => {
		ghost.remove();
		element.style.visibility = '';
	};
	const flight = ghost.animate(flightFrames(from, element.getBoundingClientRect()), {
		duration: FLIGHT_MS,
		easing: 'ease-in-out',
		fill: 'forwards'
	});
	flight.onfinish = land;
	flight.oncancel = land;
}

export function depart() {
	for (const element of document.querySelectorAll<HTMLElement>('[data-unit]')) {
		left.leave(element.dataset.unit ?? '', element.getBoundingClientRect());
	}
}

export function flying(element: HTMLElement, id: string) {
	element.dataset.unit = id;
	const from = left.take(id);
	if (from && !prefersReducedMotion()) {
		element.dataset.flying = '';
		queueMicrotask(() => fly(element, from));
	}
}

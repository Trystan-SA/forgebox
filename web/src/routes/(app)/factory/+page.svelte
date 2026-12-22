<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { Automation, EntryForm, FormUpload, HarnessInfo, HarnessKind, Router, RouterMode, EntryKind, ExitKind, Factory, LineSkill, Skill, Unit } from '#lib/api/types';
	import {
		deleteFactory,
		listHarnesses,
		listAutomations,
		reviseFactory,
		listSkills,
		listUnits,
	receiveRequest,
		rejectUnit,
		setLineSkills,
		shareSkill,
		relaunchUnit,
		takeUnit
	} from '#lib/api/client';
	import UnitJournal from '#lib/components/work/UnitJournal.svelte';
	import AttentionList from '#lib/components/work/AttentionList.svelte';
	import RunMonitor from '#lib/components/work/RunMonitor.svelte';
	import ConfirmModal from '#lib/components/ConfirmModal.svelte';
	import ContextMenu, { type MenuItem } from '#lib/components/work/ContextMenu.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import {
		addable,
		canSave,
		draftOf,
		remapped,
		rebased,
		withLineSkills,
		holdsUnits,
		isBlank,
		isDirty,
		requestOf,
		withCustomLine,
		withEntry,
		withEntryNamed,
		withExit,
		withLink,
		withExitNamed,
		withLine,
		withLineEdited,
		lineLinkRefusal,
		withLineChained,
		withMoved,
		withoutEntry,
		withoutExit,
		withoutLine,
		withoutNodes,
		withRouterMode,
		withUnlink,
		withRelink,
		type LinkEnd,
		withEntryForm,
		withExitAgent,
		removable,
		type Draft,
		namedByPerson
	} from '#lib/work/draft';
	import { poll } from '#lib/work/live';
	import { flowOf, type Edge, type Status } from '#lib/work/flow';
	import {
		SIZE,
		boundsOf,
		clampSpot,
		home,
		layoutOf,
		rectOf,
		type NodeKind,
		type Spot
	} from '#lib/work/layout';
	import { refusalMessage } from '#lib/work/links';
	import { ids, knowing, lineSkillsOf, withSkill, withoutSkill } from '#lib/skills/line';
	import FactoryCanvas from '#lib/components/work/FactoryCanvas.svelte';
	import LaunchPanel from '#lib/components/work/LaunchPanel.svelte';
	import { testEntries, type Body } from '#lib/work/replay';
	import FactoryGraph from '#lib/components/work/FactoryGraph.svelte';
	import NodePanel, { type Target } from '#lib/components/work/NodePanel.svelte';
	import { depart } from '#lib/work/flight';
	import { nodeHeight } from '#lib/work/travel';
	import { snapToGrid, toggled, type Addition, type Origin, type Pick } from '#lib/work/canvas';
	import { factoryStore, loadFactories, openNewFactory } from '#lib/stores/factories.svelte';
	import { shownFactory } from '#lib/work/nav';
	import { projectStore } from '#lib/stores/projects.svelte';
	import { pushToast } from '#lib/stores/toasts.svelte';
	import { canRelaunch, canReject, canTake, attention, lineName, onFloor, stateLabel, stations } from '#lib/work/units';
	import { failureMessage } from '#lib/work/errors';

	const factories = $derived(factoryStore.factories);
	let units = $state<Unit[]>([]);
	let launching = $state(false);
	let launchButton = $state<HTMLButtonElement | null>(null);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let selectedId = $state<string | null>(null);
	let refreshed = $state(0);
	let reason = $state('');
	let busy = $state(false);
	let skills = $state<Skill[]>([]);
	let skillsError = $state<string | null>(null);
	let lines = $state<Record<string, { busy: boolean; status: { kind: 'saved' | 'error'; message: string } | null }>>({});

	let draft = $state<Draft | null>(null);
	let automations = $state<Automation[]>([]);
	let harnesses = $state<HarnessInfo[]>([]);
	let saving = $state(false);
	let draftFor: string | null = null;
	let confirmingDelete = $state(false);
	let deleting = $state(false);

	const projectId = projectStore.selectedId ?? '';
	const LIVE_EVERY = 3000;

	const factory = $derived(shownFactory(factories, page.url.searchParams.get('factory')));
	const shown = $derived(
		factory && draft
			? { ...factory, entries: draft.entries, exits: draft.exits, lines: draft.lines }
			: factory
	);
	const blank = $derived(shown ? isBlank(shown) : false);
	const graph = $derived(shown && !blank ? stations(shown, units) : []);
	const floor = $derived(onFloor(graph));
	let selection = $state<Pick[]>([]);
	const picked = $derived(selection.length === 1 ? selection[0] : null);
	let removing = $state<Pick[] | null>(null);
	let naming = $state<string | null>(null);
	let nodeMenu = $state<{ at: Spot; items: MenuItem[]; label: string } | null>(null);
	const spots = $derived(
		shown ? layoutOf(shown.entries ?? [], shown.exits ?? [], shown.lines ?? []) : {}
	);
	const bounds = $derived(boundsOf(spots));
	const start = $derived(home(spots));
	const nodes = $derived(
		Object.entries(spots).map(([key, spot]) => {
			const [kind, ...rest] = key.split(':');
			const id = rest.join(':');
			return {
				rect:
					kind === 'line'
						? { ...rectOf(kind, spot), h: nodeHeight(floor.find((s) => s.id === id)?.units.length ?? 0) }
						: rectOf(kind as NodeKind, spot),
				key,
				on: selection.some((p) => p.kind === kind && p.id === id)
			};
		})
	);
	let canvas = $state<{ openAt: (at: Spot, lineId?: string, origin?: Origin | null) => void } | null>(null);
	const pickedStatus = $derived.by<Status>(() => {
		if (!shown || !picked) return { active: true, reason: null };
		const flow = flowOf(
			shown.entries ?? [],
			shown.exits ?? [],
			(shown.lines ?? []).map((l) => ({ id: l.automation_id, router: l.router, next: l.next ?? [] }))
		);
		const group = picked.kind === 'entry' ? flow.entries : picked.kind === 'exit' ? flow.exits : flow.lines;
		return group[picked.id] ?? { active: true, reason: null };
	});
	const locked = $derived(
		factory && draft
			? draft.lines.map((l) => l.automation_id).filter((id) => holdsUnits(units, factory.id, id))
			: factory
				? (factory.lines ?? []).map((l) => l.automation_id).filter((id) => holdsUnits(units, factory.id, id))
				: []
	);
	const target = $derived.by<Target | null>(() => {
		if (!shown || !picked) return null;
		if (picked.kind === 'entry') {
			const entry = shown.entries?.find((e) => e.id === picked?.id);
			return entry ? { kind: 'entry', entry } : null;
		}
		if (picked.kind === 'exit') {
			const exit = shown.exits?.find((e) => e.id === picked?.id);
			return exit ? { kind: 'exit', exit } : null;
		}
		const all = shown.lines ?? [];
		const index = all.findIndex((l) => l.automation_id === picked?.id);
		if (index < 0) return null;
		const state = lines[lineKey(shown.id, picked.id)] ?? { busy: false, status: null };
		return {
			kind: 'line',
			line: all[index],
			locked: locked.includes(picked.id),
			stored: (factory?.lines ?? []).some((l) => l.automation_id === picked?.id),
			busy: state.busy,
			status: state.status
		};
	});
	const savable = $derived(
		factory && draft ? canSave(draft) && isDirty(draft, factory) && !saving : false
	);
	const unsaved = $derived(factory && draft ? isDirty(draft, factory) : false);
	const addableNow = $derived(factory ? addable(draft ?? draftOf(factory), automations) : []);
	const selected = $derived(
		units.find((u) => u.id === selectedId && u.factory_id === factory?.id) ?? null
	);
	const where = $derived(
		selected
			? [stateLabel(selected.state), lineName(factories, selected.factory_id, selected.line_id)]
					.filter(Boolean)
					.join(' · ')
			: ''
	);

	$effect(() => {
		if (!loading && draft && factory && page.url.searchParams.has('edit')) {
			const addNode = page.url.searchParams.has('node');
			if (addNode) canvas?.openAt({ x: window.innerWidth / 2 - 120, y: window.innerHeight / 3 });
			void goto(`/factory?factory=${factory.id}`, { replaceState: true });
		}
	});

	$effect(() => {
		const id = factory?.id ?? null;
		untrack(() => {
			if (!factory || id === null) {
				draft = null;
				return;
			}
			if (draftFor !== id) {
				draft = draftOf(factory);
				draftFor = id;
				void loadAutomations();
				void loadHarnesses();
			}
		});
	});


	onMount(() => {
		void load();
		void loadHarnesses();
		return poll({
			every: LIVE_EVERY,
			load: async () => {
				const reloaded = await listUnits(projectId, 'factory');
				depart();
				units = reloaded;
			},
			onFailure: (err) => pushToast(failureMessage('Units not refreshed', err), 'error', 5000)
		});
	});

	async function load() {
		void loadSkills();
		try {
			const [, loadedUnits] = await Promise.all([
				loadFactories(projectId),
				listUnits(projectId, 'factory')
			]);
			units = loadedUnits;
		} catch (err) {
			error = failureMessage('Factory not loaded', err);
		} finally {
			loading = false;
		}
	}

	function change(next: (draft: Draft) => Draft) {
		if (draft) draft = next(draft);
	}

	async function loadAutomations() {
		if (automations.length > 0) return;
		try {
			automations = await listAutomations();
		} catch (err) {
			pushToast(failureMessage('Workflows not loaded', err), 'error', 5000);
		}
	}

	async function loadHarnesses() {
		if (harnesses.length > 0) return;
		try {
			harnesses = await listHarnesses();
		} catch (err) {
			pushToast(failureMessage('Harnesses not loaded', err), 'error', 5000);
		}
	}

	async function editLine(
		id: string,
		patch: { name?: string; body?: string; harness?: HarnessKind | null; model?: string; router?: Router }
	) {
		await ensureDraft();
		change((d) => withLineEdited(d, id, patch));
	}

	async function setExitAgent(id: string, patch: { harness?: HarnessKind | null; model?: string }) {
		await ensureDraft();
		change((d) => withExitAgent(d, id, patch));
	}

	async function setForm(id: string, form: EntryForm | null) {
		await ensureDraft();
		change((d) => withEntryForm(d, id, form));
	}

	async function setMode(id: string, mode: RouterMode) {
		await ensureDraft();
		change((d) => withRouterMode(d, id, mode));
	}

	async function ensureDraft() {
		if (!factory) return;
		if (!draft) draft = draftOf(factory);
		await loadAutomations();
		await loadHarnesses();
	}

	async function add(addition: Addition, lineId = '', origin: Origin | null = null, spot?: Spot) {
		await ensureDraft();
		change((d) => {
			if (addition.kind === 'entry') return withEntry(d, addition.entry, lineId);
			if (addition.kind === 'exit') return withExit(d, addition.exit, origin ? '' : lineId);
			if (addition.kind === 'script') return withCustomLine(d, 'script');
			if (addition.kind === 'agent') return withCustomLine(d, 'agent');
			if (addition.kind === 'router') return withCustomLine(d, 'router');
			return withLine(d, addition.automation);
		});
		const added = lastAdded(addition.kind);
		naming = added && namedByPerson(addition.kind) ? added.id : null;
		selection = added ? [added] : [];
		if (origin && added) await settle(origin, added);
		else if (spot && added) change((d) => withMoved(d, added, spot));
	}

	async function settle(origin: Origin, node: Pick) {
		const kind: NodeKind = node.kind;
		const size = SIZE[kind];
		const spot = clampSpot(
			snapToGrid({
				x: origin.side === 'out' ? origin.spot.x + 16 : origin.spot.x - size.w - 16,
				y: origin.spot.y - size.h / 2
			})
		);
		change((d) => withMoved(d, node, spot));
		if (node.kind === 'line' && origin.from.kind === 'line') {
			change((d) => withLineChained(d, origin.from.id, node.id));
			return;
		}
		change((d) => withLink(d, origin.from, node) ?? d);
	}

	async function connect(a: Pick, b: Pick) {
		await ensureDraft();
		if (draft && a.kind === 'line' && b.kind === 'line') {
			const refusal = lineLinkRefusal(draft, a.id, b.id);
			if (refusal) {
				pushToast(refusalMessage(refusal), 'error', 4000);
				return;
			}
		}
		change((d) => withLink(d, a, b) ?? d);
	}

	async function unlink(edge: Edge) {
		await ensureDraft();
		change((d) => withUnlink(d, edge) ?? d);
	}

	function extend(origin: Origin, client: Spot) {
		canvas?.openAt(client, '', origin);
	}

	function lastAdded(kind: Addition['kind']): Pick | null {
		if (!draft) return null;
		if (kind === 'entry') return pickOfLast('entry', draft.entries.map((e) => e.id));
		if (kind === 'exit') return pickOfLast('exit', draft.exits.map((e) => e.id));
		return pickOfLast('line', draft.lines.map((l) => l.automation_id));
	}

	function pickOfLast(kind: Pick['kind'], ids: string[]): Pick | null {
		const id = ids[ids.length - 1];
		return id === undefined ? null : { kind, id };
	}

	async function moveNode(pick: Pick, spot: Spot) {
		if (!factory) return;
		if (!draft) draft = draftOf(factory);
		change((d) => withMoved(d, pick, spot));
		await ensureDraft();
	}

	async function rename(pick: Pick, name: string) {
		await ensureDraft();
		change((d) =>
			pick.kind === 'entry'
				? withEntryNamed(d, pick.id, name)
				: pick.kind === 'exit'
					? withExitNamed(d, pick.id, name)
					: withLineEdited(d, pick.id, { name })
		);
	}

	function removeNode(pick: Pick) {
		askRemoval([pick]);
	}

	function discard() {
		if (!factory) return;
		draft = draftOf(factory);
		selection = [];
	}

	beforeNavigate(({ cancel }) => {
		if (unsaved && !window.confirm('Discard unsaved changes?')) cancel();
	});

	async function persist() {
		if (!factory || !draft || !savable) return;
		const sent = $state.snapshot(draft);
		const sentJson = JSON.stringify(sent);
		saving = true;
		try {
			const saved = await reviseFactory(factory.id, requestOf(sent));
			factoryStore.factories = factories.map((f) => (f.id === saved.id ? saved : f));
			const stored = draftOf(saved);
			selection = remapped(selection, sent, stored);
			draft = JSON.stringify(draft) === sentJson ? stored : rebased(draft, sent, stored);
		} catch (err) {
			pushToast(failureMessage('Factory not saved', err), 'error', 5000);
		} finally {
			saving = false;
		}
	}

	async function remove() {
		if (!factory) return;
		deleting = true;
		try {
			await deleteFactory(factory.id);
			factoryStore.factories = factories.filter((f) => f.id !== factory.id);
			draft = null;
			confirmingDelete = false;
			await goto('/factory');
		} catch (err) {
			confirmingDelete = false;
			pushToast(failureMessage('Factory not deleted', err), 'error', 5000);
		} finally {
			deleting = false;
		}
	}

	function onkeydown(event: KeyboardEvent) {
		if (confirmingDelete || removing) return;
		if (event.key === 'Escape' && selection.length > 0 && !typing(event.target)) selection = [];
		if (event.key !== 'Delete' && event.key !== 'Backspace') return;
		if (selection.length === 0 || typing(event.target)) return;
		event.preventDefault();
		askRemoval(selection);
	}

	function typing(target: EventTarget | null): boolean {
		return (target as HTMLElement | null)?.closest('input, textarea, select, [contenteditable]') != null;
	}

	function choose(pick: Pick, additive: boolean) {
		selection = additive ? toggled(selection, pick) : [pick];
	}

	function askRemoval(picks: Pick[]) {
		const { removed, kept } = removable(picks, locked);
		if (kept.length > 0) {
			pushToast(
				kept.length === 1 ? 'A line that holds units cannot be removed' : 'Lines that hold units cannot be removed',
				'error',
				5000
			);
		}
		if (removed.length > 0) removing = removed;
	}

	async function confirmRemoval() {
		if (!removing) return;
		const gone = removing;
		await ensureDraft();
		change((d) => withoutNodes(d, gone));
		selection = selection.filter((p) => !gone.some((g) => g.kind === p.kind && g.id === p.id));
		removing = null;
	}

	async function relink(edge: Edge, end: LinkEnd, drop: Pick | null) {
		await ensureDraft();
		change((d) => withRelink(d, edge, end, drop) ?? d);
	}

	function openMore(event: MouseEvent) {
		event.stopPropagation();
		const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
		nodeMenu = {
			at: { x: box.left, y: box.bottom + 4 },
			label: 'Factory',
			items: [{ label: 'Delete factory', danger: true, onselect: () => (confirmingDelete = true) }]
		};
	}

	function openLinkMenu(edge: Edge, at: Spot) {
		nodeMenu = {
			at,
			label: 'Link',
			items: [{ label: 'Delete link', danger: true, onselect: () => unlink(edge) }]
		};
	}

	function openNodeMenu(pick: Pick, at: Spot) {
		if (!selection.some((p) => p.kind === pick.kind && p.id === pick.id)) selection = [pick];
		const count = selection.length;
		nodeMenu = {
			at,
			label: 'Node',
			items: [
				{
					label: count > 1 ? `Delete ${count} nodes` : 'Delete',
					danger: true,
					onselect: () => askRemoval(selection)
				}
			]
		};
	}

	async function loadSkills() {
		skillsError = null;
		try {
			skills = await listSkills(projectId);
		} catch (err) {
			skillsError = failureMessage('Skills not loaded', err);
		}
	}

	function lineKey(factoryId: string, lineId: string): string {
		return `${factoryId}/${lineId}`;
	}

	function currentIds(lineId: string): string[] {
		const line = factory?.lines?.find((l) => l.automation_id === lineId);
		return ids(line?.skills ?? []);
	}

	async function saveLine(lineId: string, order: string[], known: Skill[]) {
		if (!factory) return;
		const factoryId = factory.id;
		const key = lineKey(factoryId, lineId);
		lines[key] = { busy: true, status: null };
		try {
			await setLineSkills(factoryId, lineId, order);
			const saved = lineSkillsOf(order, known);
			factoryStore.factories = factories.map((f) =>
				f.id === factoryId
					? {
							...f,
							lines: (f.lines ?? []).map((l) =>
								l.automation_id === lineId ? { ...l, skills: saved } : l
							)
						}
					: f
			);
			if (draft) draft = withLineSkills(draft, lineId, saved);
			lines[key] = { busy: false, status: { kind: 'saved', message: 'Saved' } };
		} catch (err) {
			lines[key] = { busy: false, status: { kind: 'error', message: failureMessage('Skills not saved', err) } };
		}
	}

	async function addSkill(lineId: string, skill: Skill, share: boolean) {
		let known = knowing(skills, skill);
		skills = known;
		if (share) {
			const key = factory ? lineKey(factory.id, lineId) : lineId;
			lines[key] = { busy: true, status: null };
			try {
				const shared = await shareSkill(skill.id);
				known = known.map((s) => (s.id === shared.id ? { ...s, ...shared } : s));
				skills = known;
			} catch (err) {
				lines[key] = { busy: false, status: { kind: 'error', message: failureMessage('Skill not shared', err) } };
				return;
			}
		}
		await saveLine(lineId, withSkill(currentIds(lineId), skill.id), known);
	}

	async function removeSkill(lineId: string, skill: LineSkill) {
		await saveLine(lineId, withoutSkill(currentIds(lineId), skill.id), skills);
	}

	const otherLines = $derived(
		(shown?.lines ?? [])
			.filter((l) => !(target?.kind === 'line' && l.automation_id === target.line.automation_id))
			.map((l) => ({ id: l.automation_id, name: l.name }))
	);
	const receivable = $derived(
		target?.kind === 'entry' && (factory?.entries ?? []).some((e) => e.id === target.entry.id)
	);

	async function receive(body: Body): Promise<boolean> {
		if (target?.kind !== 'entry') return false;
		return sendTo(target.entry.id, body);
	}

	async function closeTest() {
		launching = false;
		await tick();
		launchButton?.focus();
	}

	async function runTest(entryId: string, body: Body): Promise<boolean> {
		if (unsaved) await persist();
		if (unsaved) {
			pushToast('Save the factory first', 'error', 5000);
			return false;
		}
		return sendTo(entryId, body);
	}

	async function sendTo(entryId: string, body: Body): Promise<boolean> {
		if (!factory) return false;
		try {
			const unit = await receiveRequest(factory.id, entryId, body);
			units = [...units, unit];
			select(unit.id);
			pushToast('Request sent', 'success', 3000);
			return true;
		} catch (err) {
			pushToast(failureMessage('Request not sent', err), 'error', 5000);
			return false;
		}
	}

	function select(id: string) {
		selectedId = id;
		reason = '';
	}

	async function take(unit: Unit) {
		busy = true;
		try {
			await takeUnit(unit.id);
			await goto(`/workbench?unit=${unit.id}`);
		} catch (err) {
			pushToast(failureMessage('Not taken', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}

	async function relaunch(unit: Unit) {
		busy = true;
		try {
			const relaunched = await relaunchUnit(unit.id);
			units = units.map((u) => (u.id === relaunched.id ? relaunched : u));
		} catch (err) {
			pushToast(failureMessage('Not relaunched', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}

	async function reject(event: SubmitEvent, unit: Unit) {
		event.preventDefault();
		busy = true;
		try {
			const rejected = await rejectUnit(unit.id, reason.trim());
			units = units.map((u) => (u.id === rejected.id ? rejected : u));
			reason = '';
		} catch (err) {
			pushToast(failureMessage('Not rejected', err), 'error', 5000);
		} finally {
			busy = false;
		}
	}

	let firstName = $state('');
	let creating = $state(false);

	async function createNamed() {
		const name = firstName.trim();
		if (!name || creating) return;
		creating = true;
		try {
			if (await openNewFactory(name, true)) firstName = '';
		} finally {
			creating = false;
		}
	}
</script>

<svelte:window {onkeydown} onbeforeunload={(event) => unsaved && event.preventDefault()} />

<div class="factory">
	{#if loading}
		<p class="factory__note">Loading</p>
	{:else if error}
		<p class="factory__error">{error}</p>
	{:else if !factory}
		<section class="board" aria-label="Factory">
			<div class="board__main">
				<div class="board__canvas">
					<FactoryCanvas
						addable={[]}
						onadd={() => {}}
						onprepare={() => {}}
						empty
						{bounds}
						home={start}
						nodes={[]}
						onclear={() => {}}
						onmarquee={() => {}}
						onnode={() => {}}
						onstart={createNamed}
						startDisabled={creating || !firstName.trim()}
					>
						{#snippet children()}{/snippet}
						{#snippet naming()}
							<label for="factory-name">Name</label>
							<input
								id="factory-name"
								bind:value={firstName}
								onkeydown={(event) => event.key === 'Enter' && createNamed()}
								placeholder="Product factory"
								autocomplete="off"
								disabled={creating}
							/>
						{/snippet}
					</FactoryCanvas>
				</div>
			</div>
		</section>
	{:else}
		{#if skillsError}
			<div class="factory__alert">
				<LoadError message={skillsError} onaction={loadSkills} />
			</div>
		{/if}

		<section class="board" aria-label="Factory">
			<div class="board__main">
				<div class="board__canvas">
					<div class="tools">
						{#if draft}
							<div class="tools__bar">
								<input class="tools__name" aria-label="Factory name" bind:value={draft.name} />
								{#if unsaved}
									<span class="tools__state" role="status">Unsaved changes</span>
									<button type="button" class="btn-ghost tools__button" disabled={saving} onclick={discard}>Discard</button>
									<button type="button" class="btn-primary tools__button" disabled={!savable} onclick={persist}>
										{saving ? 'Saving' : 'Save'}
									</button>
								{/if}
								<button type="button" class="tools__more" aria-label="More" aria-haspopup="menu" onclick={openMore}>
									<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
										<circle cx="5" cy="12" r="1.75" /><circle cx="12" cy="12" r="1.75" /><circle cx="19" cy="12" r="1.75" />
									</svg>
								</button>
							</div>
						{:else}
							<div class="tools__bar">
								<h1 class="tools__title">{factory.name}</h1>
							</div>
						{/if}
					</div>

					<FactoryCanvas
						bind:this={canvas}
						addable={addableNow}
						onadd={add}
						onprepare={loadAutomations}
						empty={blank}
						starts={false}
						{bounds}
						home={start}
						{nodes}
						onclear={() => (selection = [])}
						onmarquee={(picks) => (selection = picks)}
						onnode={openNodeMenu}
					>
						<FactoryGraph
							entries={shown?.entries ?? []}
							exits={shown?.exits ?? []}
							factoryId={factory.id}
							stations={floor}
							{harnesses}
							{spots}
							onmove={moveNode}
							onconnect={connect}
							onrename={rename}
							onunlink={unlink}
							onlinkmenu={openLinkMenu}
							onrelink={relink}
							onextend={extend}
							{selection}
							onpick={choose}
							selected={selected?.id ?? null}
							onselect={select}
						/>
					</FactoryCanvas>
					<AttentionList
						units={attention(graph)}
						lineOf={(unit) => lineName(factories, unit.factory_id, unit.line_id)}
						selected={selected?.id ?? null}
						onselect={select}
							{busy}
							onrelaunch={relaunch}
					/>
					{#if !launching && !selected}
						<button type="button" class="launch-button" bind:this={launchButton} onclick={() => (launching = true)}>
							<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M7 4.5v15l12-7.5z" /></svg>
							Launch
						</button>
					{/if}
			{#if selected}
				<section class="factory__unit" aria-label="Selected unit of work">
					<div class="factory__unit-text">
						<h2>{selected.title}</h2>
						<p class="factory__where">{where}</p>
						{#if selected.reason}
							<p>{selected.reason}</p>
						{/if}
					</div>
					{#if canTake(selected)}
						<div class="factory__actions">
							{#if canRelaunch(selected)}
								<button type="button" class="btn-primary" disabled={busy} onclick={() => relaunch(selected)}>
									Relaunch
								</button>
							{/if}
							<button
								type="button"
								class={canRelaunch(selected) ? 'btn-secondary' : 'btn-primary'}
								disabled={busy}
								onclick={() => take(selected)}
							>
								Take to workbench
							</button>
						</div>
					{:else if canReject(selected)}
						<form class="factory__reject" onsubmit={(event) => reject(event, selected)}>
							<label for="reject-reason">Reason</label>
							<input id="reject-reason" bind:value={reason} />
							<button type="submit" class="btn-secondary" disabled={busy || !reason.trim()}>Reject</button>
						</form>
					{/if}
					<button type="button" class="factory__close" aria-label="Close unit" onclick={() => (selectedId = null)}>
						<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
							<path d="M6 6l12 12M18 6L6 18" />
						</svg>
					</button>
					<div class="factory__journal">
						<RunMonitor unit={selected} onrefresh={() => (refreshed += 1)} />
					</div>
					<div class="factory__journal">
						<UnitJournal unitId={selected.id} version={`${selected.updated_at}:${refreshed}`} {factories} />
					</div>
				</section>
			{/if}
				</div>
				{#if target}
					<NodePanel
						{target}
						{naming}
						onnamed={() => (naming = null)}
						{skills}
						status={pickedStatus}
						onrename={rename}
						{harnesses}
						onedit={editLine}
						onmode={setMode}
						onform={setForm}
						onexitagent={setExitAgent}
						others={otherLines}
						onremove={removeNode}
						onaddskill={addSkill}
						onremoveskill={removeSkill}
						onreceive={receivable ? receive : null}
						onclose={() => (selection = [])}
					/>
				{/if}
			</div>

			{#if draft && factory && launching}
				<LaunchPanel
					projectId={factory.project_id}
					{factory}
					{factories}
					entries={testEntries(factory)}
					dirty={unsaved}
					onrun={runTest}
					onclose={closeTest}
				/>
			{/if}
		</section>

	{/if}
</div>

{#if nodeMenu}
	<ContextMenu at={nodeMenu.at} items={nodeMenu.items} label={nodeMenu.label} onclose={() => (nodeMenu = null)} />
{/if}

<ConfirmModal
	open={removing !== null}
	title={removing && removing.length > 1 ? 'Delete nodes' : 'Delete node'}
	message={removing && removing.length > 1
		? `Delete these ${removing.length} nodes? Their links are removed too.`
		: 'Delete this node? Its links are removed too.'}
	confirmLabel="Delete"
	variant="danger"
	onConfirm={confirmRemoval}
	onCancel={() => (removing = null)}
/>

<ConfirmModal
	open={confirmingDelete}
	title="Delete factory"
	message={factory ? `Delete ${factory.name}? Its lines and entries are removed. Workflows and skills stay.` : ''}
	confirmLabel="Delete"
	variant="danger"
	busy={deleting}
	onConfirm={remove}
	onCancel={() => (confirmingDelete = false)}
/>

<style lang="scss">
	.board {
		position: relative;
		display: flex;
		flex-direction: column;
		flex: 1 1 auto;
		min-height: 0;

		&__main {
			display: flex;
			flex: 1 1 auto;
			min-height: 0;
			overflow: hidden;
		}

		&__canvas {
			position: relative;
			display: flex;
			flex-direction: column;
			flex: 1 1 auto;
			min-width: 0;
			min-height: 0;
		}
	}

	.launch-button {
		@include btn;
		position: absolute;
		z-index: 5;
		bottom: $space-6;
		left: 50%;
		gap: $space-2;
		padding-left: $space-4;
		padding-right: $space-5;
		color: $neutral-0;
		background: $primary-600;
		border-radius: $radius-full;
		box-shadow: $shadow-md;
		transform: translateX(-50%);

		svg { width: 1rem; height: 1rem; }
		&:hover { background: $primary-700; }
		&:focus-visible { outline: 2px solid $primary-500; outline-offset: 2px; }
	}

	.tools {
		position: absolute;
		z-index: 5;
		top: $space-3;
		left: $space-3;
		max-width: calc(100% - 8rem);

		&__bar {
			display: flex;
			align-items: center;
			gap: $space-2;
			padding: $space-1 $space-1 $space-1 $space-3;
			background: $neutral-0;
			border: 1px solid $neutral-200;
			border-radius: $radius-lg;
			box-shadow: $shadow-sm;
		}

		&__title {
			min-width: 0;
			font-size: $text-sm;
			font-weight: $font-semibold;
			color: $neutral-900;
			@include truncate;
		}

		&__button {
			flex: 0 0 auto;
			padding-top: $space-1;
			padding-bottom: $space-1;
		}

		&__state {
			flex-shrink: 0;
			font-size: $text-xs;
			color: $neutral-500;

		}

		&__name {
			@include input-base;
			width: 12rem;
			min-width: 0;
			padding-top: $space-1;
			padding-bottom: $space-1;
		}


		&__more {
			display: inline-flex;
			align-items: center;
			justify-content: center;
			flex: 0 0 auto;
			width: 1.75rem;
			height: 1.75rem;
			padding: 0;
			color: $neutral-600;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }

			&:hover { background: $neutral-100; color: $neutral-900; }
			&:focus-visible { outline: 2px solid $primary-500; }
		}
	}

	.factory {
		display: flex;
		flex-direction: column;
		height: 100%;

		&__alert { padding: $space-3 $space-4 0; }

		&__note {
			padding: $space-8 $space-6;
			font-size: $text-sm;
			color: $neutral-500;
		}

		&__error {
			padding: $space-8 $space-6;
			font-size: $text-sm;
			color: $error-600;
		}
		&__unit {
			@include card;
			position: absolute;
			left: $space-4;
			bottom: $space-4;
			width: min(40rem, calc(100% - #{$space-8}));
			max-height: calc(100% - #{$space-8});
			overflow-y: auto;
			display: flex;
			align-items: flex-end;
			justify-content: space-between;
			gap: $space-6;
			flex-wrap: wrap;
			padding: $space-6;
		}

		&__close {
			position: absolute;
			top: $space-2;
			right: $space-2;
			display: inline-flex;
			width: 1.75rem;
			height: 1.75rem;
			align-items: center;
			justify-content: center;
			padding: 0;
			color: $neutral-600;
			background: transparent;
			border: none;
			border-radius: $radius-md;
			cursor: pointer;

			svg { width: 1rem; height: 1rem; }

			&:hover { background: $neutral-100; }
			&:focus-visible { outline: 2px solid $primary-500; }
		}

		&__unit-text {
			display: flex;
			flex-direction: column;
			gap: $space-1;
			min-width: 0;
			font-size: $text-sm;
			color: $neutral-700;

			h2 {
				font-size: $text-lg;
				font-weight: $font-semibold;
				color: $neutral-900;
			}
		}

		&__where { color: $neutral-500; }

		&__journal { flex: 1 1 100%; min-width: 0; }

		&__actions {
			display: flex;
			flex-wrap: wrap;
			gap: $space-2;
		}

		&__reject {
			display: flex;
			align-items: flex-end;
			gap: $space-2;
			flex-wrap: wrap;

			label {
				width: 100%;
				font-size: $text-sm;
				font-weight: $font-medium;
				color: $neutral-700;
			}

			input {
				@include input-base;
				width: 16rem;
				max-width: 100%;
			}
		}
	}
</style>

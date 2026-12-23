import type {
	Task,
	Provider,
	CreateProviderRequest,
	AuditEntry,
	CreateTaskRequest,
	TaskEvent,
	ToolCall,
	LoginRequest,
	LoginResponse,
	SetupStatusResponse,
	SetupRequest,
	SetupResponse,
	Automation,
	Agent,
	CreateAgentRequest,
	UpdateAgentRequest,
	App,
	CreateAppRequest,
	Unit,
	UnitPlace,
	CreateUnitRequest,
	UpdateUnitRequest,
	SendUnitRequest,
	Factory,
	CreateFactoryRequest,
	ReviseFactoryRequest,
	Skill,
	SkillDetail,
	SkillScope,
	CreateSkillRequest,
	UpdateSkillRequest,
	UnitSkill,
	Project,
	CreateProjectRequest,
	GitHubApp,
	GitHubRepository,
	GitHubShared,
	GitHubDevice,
	GitHubDevicePoll,
	GitHubConnection,
	HarnessInfo,
	UnitRecord,
	UnitRun,
	ProjectCommand,
	ProjectCommandRequest,
	WorkbenchAgent,
	WorkbenchSession,
	WorkbenchTerminal,
	WorkbenchTerminalKind,
	WorkbenchTerminals,
	UnitWithHistory,
	Diagnosis,
	DoctorProvider
} from './types';
import type { FormUpload, UnitAttachment } from '#lib/api/types';
import { getBaseUrl } from '#lib/platform';
import { forgetSession, shouldSignOut } from './session';
import { ApiError, describeRequest, serverMessage } from './error';
import { subscribe as subscribeSocket } from '#lib/stores/socket.svelte';

function getToken(): string | null {
	if (typeof window === 'undefined') return null;
	return localStorage.getItem('forgebox_token');
}

export { ApiError };

async function failed(res: Response, path: string, method: string | undefined): Promise<ApiError> {
	return new ApiError(describeRequest(path, method), res.status, serverMessage(await res.text()));
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
	const base = getBaseUrl();
	const token = getToken();
	const headers: Record<string, string> = {
		'Content-Type': 'application/json',
		...(token ? { Authorization: `Bearer ${token}` } : {})
	};

	const res = await fetch(`${base}${path}`, {
		headers,
		...init
	});

	if (!res.ok) {
		if (shouldSignOut(res.status, token !== null, path)) {
			forgetSession(localStorage, (path) => window.location.assign(path));
		}
		throw await failed(res, path, init?.method);
	}

	return res.json();
}

export async function checkSetupStatus(): Promise<SetupStatusResponse> {
	return request('/setup/status');
}

export async function verifySetupPassword(setupPassword: string): Promise<void> {
	await request('/setup/verify', {
		method: 'POST',
		body: JSON.stringify({ setup_password: setupPassword })
	});
}

export async function setupAccount(req: SetupRequest): Promise<SetupResponse> {
	return request('/setup', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function login(req: LoginRequest): Promise<LoginResponse> {
	return request('/auth/login', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function createTask(
	req: CreateTaskRequest
): Promise<{ task_id: string; status: string }> {
	return request('/tasks', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function getTask(id: string): Promise<Task> {
	return request(`/tasks/${id}`);
}

export async function listTasks(): Promise<Task[]> {
	return (await request<Task[] | null>('/tasks')) ?? [];
}

export async function cancelTask(
	id: string
): Promise<{ task_id: string; status: string }> {
	return request(`/tasks/${id}`, { method: 'DELETE' });
}

export function streamTask(id: string, onEvent: (event: TaskEvent) => void): () => void {
	type TokenPayload = { task_id: string; delta: string };
	type StatusPayload = { task_id: string; status?: TaskEvent['status']; error?: string };

	const unsubToken = subscribeSocket('task.token', (raw) => {
		const p = raw as TokenPayload;
		if (p?.task_id !== id) return;
		onEvent({ type: 'text_delta', text: p.delta });
	});

	const unsubStatus = subscribeSocket('task.updated', (raw) => {
		const p = raw as StatusPayload;
		if (p?.task_id !== id) return;
		if (p.error) {
			onEvent({ type: 'error', error: p.error });
		} else if (p.status) {
			onEvent({ type: 'status_update', status: p.status });
		}
	});

	type ApprovalPendingPayload = {
		task_id: string;
		approval_id: string;
		tool_call: ToolCall | null;
	};
	type ApprovalResolvedPayload = {
		task_id: string;
		approval_id: string;
		approved: boolean;
	};

	const unsubPending = subscribeSocket('task.tool_pending_approval', (raw) => {
		const p = raw as ApprovalPendingPayload;
		if (p?.task_id !== id) return;
		onEvent({
			type: 'tool_pending_approval',
			approval_id: p.approval_id,
			tool_call: p.tool_call ?? undefined
		});
	});

	const unsubResolved = subscribeSocket('task.tool_approval_resolved', (raw) => {
		const p = raw as ApprovalResolvedPayload;
		if (p?.task_id !== id) return;
		onEvent({
			type: 'tool_approval_resolved',
			approval_id: p.approval_id,
			approved: p.approved
		});
	});

	return () => {
		unsubToken();
		unsubStatus();
		unsubPending();
		unsubResolved();
	};
}

export async function listProviders(): Promise<Provider[]> {
	return (await request<Provider[] | null>('/providers')) ?? [];
}

export async function createProvider(req: CreateProviderRequest): Promise<Provider> {
	return request('/providers', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function deleteProvider(id: string): Promise<{ id: string; status: string }> {
	return request(`/providers/${id}`, { method: 'DELETE' });
}

export async function listAutomations(): Promise<Automation[]> {
	return (await request<Automation[] | null>('/automations')) ?? [];
}

export async function listHarnesses(): Promise<HarnessInfo[]> {
	return (await request<HarnessInfo[] | null>('/harnesses')) ?? [];
}

export async function listAgents(): Promise<Agent[]> {
	return (await request<Agent[] | null>('/agents')) ?? [];
}

export async function createAgent(req: CreateAgentRequest): Promise<Agent> {
	return request('/agents', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function getAgent(id: string): Promise<Agent> {
	return request(`/agents/${id}`);
}

export async function updateAgent(id: string, req: UpdateAgentRequest): Promise<Agent> {
	return request(`/agents/${id}`, {
		method: 'PUT',
		body: JSON.stringify(req)
	});
}

export async function deleteAgent(id: string): Promise<{ status: string }> {
	return request(`/agents/${id}`, { method: 'DELETE' });
}

export async function listApps(): Promise<App[]> {
	return (await request<App[] | null>('/apps')) ?? [];
}

export async function createApp(req: CreateAppRequest): Promise<App> {
	return request('/apps', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function getApp(id: string): Promise<App> {
	return request(`/apps/${id}`);
}

export async function deleteApp(id: string): Promise<{ status: string }> {
	return request(`/apps/${id}`, { method: 'DELETE' });
}

export async function listAuditEntries(): Promise<AuditEntry[]> {
	return (await request<AuditEntry[] | null>('/audit')) ?? [];
}

export async function listProjects(): Promise<Project[]> {
	return (await request<Project[] | null>('/projects')) ?? [];
}

export async function createProject(req: CreateProjectRequest): Promise<Project> {
	return request('/projects', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function listGitHubApps(): Promise<GitHubApp[]> {
	return (await request<GitHubApp[] | null>('/github/apps')) ?? [];
}

export async function connectGitHub(code: string): Promise<GitHubApp> {
	return request('/github/apps', {
		method: 'POST',
		body: JSON.stringify({ code })
	});
}

export async function listGitHubRepositories(): Promise<GitHubRepository[]> {
	return (await request<GitHubRepository[] | null>('/github/repositories')) ?? [];
}

export async function getGitHubShared(): Promise<GitHubShared> {
	return request('/github/shared');
}

export async function startGitHubDevice(): Promise<GitHubDevice> {
	return request('/github/device', { method: 'POST' });
}

export async function pollGitHubDevice(handle: string): Promise<GitHubDevicePoll> {
	return request('/github/device/poll', {
		method: 'POST',
		body: JSON.stringify({ handle })
	});
}

export async function listGitHubConnections(): Promise<GitHubConnection[]> {
	return (await request<GitHubConnection[] | null>('/github/connections')) ?? [];
}

export async function deleteGitHubConnection(id: string): Promise<void> {
	await request(`/github/connections/${id}`, { method: 'DELETE' });
}

export async function listUnits(projectId: string, place?: UnitPlace): Promise<Unit[]> {
	const query = new URLSearchParams({ project_id: projectId, ...(place ? { place } : {}) });
	return (await request<Unit[] | null>(`/units?${query}`)) ?? [];
}

export async function searchRequests(query: Record<string, string>): Promise<Unit[]> {
	return (await request<Unit[] | null>(`/units?${new URLSearchParams(query)}`)) ?? [];
}

export async function getUnit(id: string): Promise<UnitWithHistory> {
	return request(`/units/${id}`);
}

export async function createUnit(req: CreateUnitRequest): Promise<Unit> {
	return request('/units', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function listJournal(id: string): Promise<UnitRecord[]> {
	return (await request<UnitRecord[] | null>(`/units/${id}/journal`)) ?? [];
}

export async function getClaudeSignIn(): Promise<{ signed_in: boolean }> {
	return request<{ signed_in: boolean }>('/workbench/claude/sign-in');
}

export async function startClaudeSignIn(): Promise<{ url: string }> {
	return request('/workbench/claude/sign-in', { method: 'POST' });
}

export async function finishClaudeSignIn(code: string): Promise<void> {
	await request('/workbench/claude/sign-in/code', { method: 'POST', body: JSON.stringify({ code }) });
}

export async function saveClaudeToken(token: string): Promise<void> {
	await request('/workbench/claude/token', { method: 'PUT', body: JSON.stringify({ token }) });
}

export async function disconnectClaude(): Promise<void> {
	await request('/workbench/claude/token', { method: 'DELETE' });
}

export async function listRuns(id: string): Promise<UnitRun[]> {
	return (await request<UnitRun[] | null>(`/units/${id}/runs`)) ?? [];
}

export async function receiveRequest(
	factoryId: string,
	entryId: string,
	body: { text: string } | { fields: Record<string, string | FormUpload> }
): Promise<Unit> {
	return request(`/factories/${factoryId}/entries/${entryId}/requests`, {
		method: 'POST',
		body: JSON.stringify(body)
	});
}

export async function listAttachments(unitId: string): Promise<UnitAttachment[]> {
	return request(`/units/${unitId}/attachments`);
}

export async function attachmentUrl(unitId: string, id: string): Promise<string> {
	const path = `/units/${unitId}/attachments/${id}`;
	const token = getToken();
	const res = await fetch(`${getBaseUrl()}${path}`, {
		headers: token ? { Authorization: `Bearer ${token}` } : {}
	});
	if (!res.ok) throw await failed(res, path, 'GET');
	return URL.createObjectURL(await res.blob());
}

export async function updateUnit(id: string, req: UpdateUnitRequest): Promise<Unit> {
	return request(`/units/${id}`, {
		method: 'PUT',
		body: JSON.stringify(req)
	});
}

export async function takeUnit(id: string): Promise<Unit> {
	return request(`/units/${id}/take`, { method: 'POST' });
}

export async function relaunchUnit(id: string): Promise<Unit> {
	return request(`/units/${id}/relaunch`, { method: 'POST' });
}

export async function listDiagnoses(id: string): Promise<Diagnosis[]> {
	return (await request<Diagnosis[] | null>(`/units/${id}/diagnoses`)) ?? [];
}

export async function askDiagnosis(id: string, provider: string, model: string): Promise<Diagnosis> {
	return request(`/units/${id}/diagnoses`, { method: 'POST', body: JSON.stringify({ provider, model }) });
}

export async function listDoctorProviders(): Promise<DoctorProvider[]> {
	return (await request<DoctorProvider[] | null>('/doctor/providers')) ?? [];
}

export async function replayRun(id: string, runId: string): Promise<Unit> {
	return request(`/units/${id}/runs/${runId}/replay`, { method: 'POST' });
}

export async function cancelRun(id: string): Promise<Unit> {
	return request(`/units/${id}/cancel`, { method: 'POST' });
}

export async function continueUnit(id: string): Promise<Unit> {
	return request(`/units/${id}/continue`, { method: 'POST' });
}

export async function pauseRun(id: string, paused: boolean): Promise<void> {
	await request(`/units/${id}/${paused ? 'pause' : 'resume'}`, { method: 'POST' });
}

export async function sendUnit(id: string, req: SendUnitRequest): Promise<Unit> {
	return request(`/units/${id}/send`, {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function rejectUnit(id: string, reason: string): Promise<Unit> {
	return request(`/units/${id}/reject`, {
		method: 'POST',
		body: JSON.stringify({ reason })
	});
}

export async function listFactories(projectId: string): Promise<Factory[]> {
	const query = new URLSearchParams({ project_id: projectId });
	return (await request<Factory[] | null>(`/factories?${query}`)) ?? [];
}

export async function createFactory(req: CreateFactoryRequest): Promise<Factory> {
	return request('/factories', {
		method: 'POST',
		body: JSON.stringify(req)
	});
}

export async function reviseFactory(id: string, req: ReviseFactoryRequest): Promise<Factory> {
	return request(`/factories/${id}`, {
		method: 'PUT',
		body: JSON.stringify(req)
	});
}

export async function deleteFactory(id: string): Promise<void> {
	await request(`/factories/${id}`, { method: 'DELETE' });
}

export async function startWorkbenchSession(
	unitId: string,
	agent: WorkbenchAgent = 'copilot'
): Promise<WorkbenchSession> {
	return request(`/units/${unitId}/session`, {
		method: 'POST',
		body: JSON.stringify({ agent })
	});
}

export async function startWorkbenchPreview(unitId: string): Promise<WorkbenchSession> {
	return request(`/units/${unitId}/preview`, { method: 'POST' });
}

export async function getWorkbenchSession(unitId: string): Promise<WorkbenchSession | null> {
	try {
		return await request<WorkbenchSession>(`/units/${unitId}/session`);
	} catch (err) {
		if (err instanceof ApiError && err.status === 404) return null;
		throw err;
	}
}

export async function stopWorkbenchSession(unitId: string): Promise<WorkbenchSession> {
	return request(`/units/${unitId}/session`, { method: 'DELETE' });
}

export async function deleteUnit(unitId: string): Promise<void> {
	await request(`/units/${unitId}`, { method: 'DELETE' });
}

export async function listWorkbenchTerminals(unitId: string): Promise<WorkbenchTerminals> {
	return request(`/units/${unitId}/session/terminals`);
}

export async function openWorkbenchTerminal(
	unitId: string,
	kind?: WorkbenchTerminalKind
): Promise<WorkbenchTerminal> {
	return request(`/units/${unitId}/session/terminals`, {
		method: 'POST',
		body: JSON.stringify(kind ? { kind } : {})
	});
}

export async function closeWorkbenchTerminal(unitId: string, terminalId: string): Promise<void> {
	await request(`/units/${unitId}/session/terminals/${terminalId}`, { method: 'DELETE' });
}

export async function listCommands(projectId: string): Promise<ProjectCommand[]> {
	return (await request<ProjectCommand[] | null>(`/projects/${projectId}/commands`)) ?? [];
}

export async function addCommand(
	projectId: string,
	req: ProjectCommandRequest
): Promise<ProjectCommand> {
	return request(`/projects/${projectId}/commands`, { method: 'POST', body: JSON.stringify(req) });
}

export async function reviseCommand(
	projectId: string,
	commandId: string,
	req: ProjectCommandRequest
): Promise<ProjectCommand> {
	return request(`/projects/${projectId}/commands/${commandId}`, {
		method: 'PUT',
		body: JSON.stringify(req)
	});
}

export async function removeCommand(projectId: string, commandId: string): Promise<void> {
	await request(`/projects/${projectId}/commands/${commandId}`, { method: 'DELETE' });
}

export async function runWorkbenchCommand(
	unitId: string,
	commandId: string
): Promise<WorkbenchTerminal> {
	return request(`/units/${unitId}/session/commands/${commandId}/run`, { method: 'POST' });
}

export async function listSkills(projectId: string, scope?: SkillScope): Promise<Skill[]> {
	const query = new URLSearchParams({ project_id: projectId });
	if (scope) query.set('scope', scope);
	return (await request<Skill[] | null>(`/skills?${query}`)) ?? [];
}

export async function createSkill(req: CreateSkillRequest): Promise<Skill> {
	return request('/skills', { method: 'POST', body: JSON.stringify(req) });
}

export async function getSkill(id: string): Promise<SkillDetail> {
	return request(`/skills/${id}`);
}

export async function updateSkill(id: string, req: UpdateSkillRequest): Promise<Skill> {
	return request(`/skills/${id}`, { method: 'PUT', body: JSON.stringify(req) });
}

export async function deleteSkill(id: string): Promise<void> {
	await request(`/skills/${id}`, { method: 'DELETE' });
}

export async function shareSkill(id: string): Promise<Skill> {
	return request(`/skills/${id}/share`, { method: 'POST' });
}

export async function unshareSkill(id: string): Promise<Skill> {
	return request(`/skills/${id}/unshare`, { method: 'POST' });
}

export async function listUnitSkills(unitId: string): Promise<UnitSkill[]> {
	return (await request<UnitSkill[] | null>(`/units/${unitId}/skills`)) ?? [];
}

export async function setUnitDisabledSkills(unitId: string, disabled: string[]): Promise<void> {
	await request(`/units/${unitId}/skills`, {
		method: 'PUT',
		body: JSON.stringify({ disabled })
	});
}

export async function setLineSkills(
	factoryId: string,
	automationId: string,
	skills: string[]
): Promise<void> {
	await request(`/factories/${factoryId}/lines/${automationId}/skills`, {
		method: 'PUT',
		body: JSON.stringify({ skills })
	});
}

export type TaskStatus = 'pending' | 'running' | 'completed' | 'failed' | 'cancelled';

export type UserRole = 'admin' | 'manager' | 'user';

export interface User {
	id: string;
	name: string;
	email: string;
	role: UserRole;
	team_id?: string;
	created_at: string;
}

export interface Task {
	id: string;
	status: TaskStatus;
	prompt: string;
	result?: string;
	provider: string;
	model: string;
	user_id: string;
	session_id: string;
	cost: number;
	tokens_in: number;
	tokens_out: number;
	error?: string;
	created_at: string;
	started_at?: string;
	completed_at?: string;
}

export interface ToolCall {
	id: string;
	name: string;
	input: string;
}

export interface ToolResult {
	tool_call_id: string;
	content: string;
	is_error: boolean;
}

export type ProviderType = 'anthropic-api' | 'openai' | 'ollama';

export interface ProviderModel {
	id: string;
	name: string;
	max_input_tokens: number;
	max_output_tokens: number;
	supports_tools: boolean;
	supports_vision: boolean;
}

export interface Provider {
	name: string;
	version: string;
	type: 'provider';
	builtin: boolean;
	id?: string;
	provider_type?: ProviderType;
	models?: ProviderModel[];
}

export interface CreateProviderRequest {
	type: ProviderType;
	config: Record<string, unknown>;
}

export interface AuditEntry {
	id: string;
	timestamp: string;
	user_id: string;
	task_id: string;
	action: string;
	tool?: string;
	decision: 'allow' | 'deny';
	reason?: string;
}

export interface CreateTaskRequest {
	prompt: string;
	provider?: string;
	model?: string;
	timeout?: string;
	memory_mb?: number;
	vcpus?: number;
	network_access?: boolean;
}

export type TaskEventType =
	| 'connected'
	| 'status_update'
	| 'text_delta'
	| 'tool_call'
	| 'tool_result'
	| 'tool_pending_approval'
	| 'tool_approval_resolved'
	| 'error'
	| 'done';

export interface TaskEvent {
	type: TaskEventType;
	text?: string;
	tool_call?: ToolCall;
	result?: ToolResult;
	error?: string;
	status?: TaskStatus;
	approval_id?: string;
	approved?: boolean;
}

export type AutomationSharing = 'personal' | 'team' | 'org';

export interface Automation {
	id: string;
	name: string;
	description: string;
	created_by: string;
	sharing: AutomationSharing;
	team_id?: string;
	trigger: string;
	nodes: string;
	edges: string;
	enabled: boolean;
	created_at: string;
	updated_at: string;
}

export type AgentSharing = 'personal' | 'team' | 'org';
export type AgentRole = 'worker' | 'orchestrator';

export interface Agent {
	id: string;
	name: string;
	description: string;
	role: AgentRole;
	system_prompt: string;
	provider: string;
	model: string;
	tools: string;
	sharing: AgentSharing;
	team_id?: string;
	created_by: string;
	created_at: string;
	updated_at: string;
}

export interface CreateAgentRequest {
	name: string;
	description?: string;
	role?: AgentRole;
	system_prompt?: string;
	provider?: string;
	model?: string;
	tools?: string;
	sharing?: AgentSharing;
	team_id?: string;
}

export interface UpdateAgentRequest {
	name?: string;
	description?: string;
	role?: AgentRole;
	system_prompt?: string;
	provider?: string;
	model?: string;
	tools?: string;
	sharing?: AgentSharing;
	team_id?: string;
}

export type AppStatus = 'draft' | 'deploying' | 'running' | 'stopped' | 'error';
export type AppSharing = 'personal' | 'team' | 'org';

export interface App {
	id: string;
	name: string;
	description: string;
	created_by: string;
	sharing: AppSharing;
	team_id?: string;
	status: AppStatus;
	tools: string;
	config: string;
	url: string;
	enabled: boolean;
	created_at: string;
	updated_at: string;
}

export interface CreateAppRequest {
	name: string;
	description?: string;
	sharing?: AppSharing;
	team_id?: string;
	tools?: string;
	config?: string;
}

export interface LoginRequest {
	email: string;
	password: string;
}

export interface LoginResponse {
	token: string;
	user: User;
}

export interface SetupStatusResponse {
	setup_required: boolean;
}

export interface SetupRequest {
	name: string;
	email: string;
	password: string;
	setup_password: string;
}

export interface SetupResponse {
	id: string;
	name: string;
	email: string;
	role: string;
}

export interface Project {
	id: string;
	name: string;
	repository: string;
	created_by: string;
	created_at: string;
	updated_at: string;
}

export interface CreateProjectRequest {
	repository: string;
	name?: string;
}

export interface GitHubApp {
	id: string;
	name: string;
	slug: string;
	owner: string;
	url: string;
	install_url: string;
	created_by: string;
	created_at: string;
}

export interface GitHubRepository {
	name: string;
	repository: string;
	private: boolean;
}

export interface GitHubShared {
	available: boolean;
	install_url: string;
}

export interface GitHubDevice {
	handle: string;
	user_code: string;
	verification_uri: string;
	interval: number;
	expires_in: number;
}

export type DevicePollStatus = 'pending' | 'slow_down' | 'expired' | 'denied' | 'connected';

export interface GitHubDevicePoll {
	status: DevicePollStatus;
	login?: string;
}

export interface GitHubConnection {
	id: string;
	login: string;
	created_by: string;
	created_at: string;
}

export type UnitPlace = 'workbench' | 'factory';

export type UnitState = '' | 'in_progress' | 'waiting' | 'stalled' | 'rejected' | 'done';

export interface Unit {
	id: string;
	project_id: string;
	title: string;
	request: string;
	branch: string;
	place: UnitPlace;
	holder: string;
	factory_id: string;
	line_id: string;
	node_id: string;
	state: UnitState;
	reason: string;
	created_by: string;
	created_at: string;
	updated_at: string;
}

export type RecordKind =
	| 'changes'
	| 'opened'
	| 'received'
	| 'sent'
	| 'taken'
	| 'moved'
	| 'state'
	| 'prompt'
	| 'setup'
	| 'thought'
	| 'output'
	| 'failed'
	| 'action'
	| 'result';

export interface Usage {
	input_tokens: number;
	cache_read_tokens: number;
	cache_write_tokens: number;
	output_tokens: number;
}

export type RunStatus = 'running' | 'succeeded' | 'failed' | 'stopped';

export interface QuotaWindow {
	used: number;
	spent: number;
	resets_at: number;
}

export interface RunQuota {
	five_hour: QuotaWindow | null;
	seven_day: QuotaWindow | null;
}

export type AdviceAxis = 'speed' | 'cost' | 'human_intervention' | 'quality';

export interface Advice {
	axis: AdviceAxis;
	target: 'request' | 'factory' | 'people';
	subject: string;
	title: string;
	evidence: string;
	action: string;
}

export interface Diagnosis {
	id: string;
	unit_id: string;
	provider: string;
	model: string;
	status: 'running' | 'succeeded' | 'failed';
	requested_by: string;
	summary: string;
	advice: Advice[];
	error: string;
	input_tokens: number;
	cache_read_tokens: number;
	cache_write_tokens: number;
	output_tokens: number;
	cost_usd: number | null;
	created_at: string;
	ended_at: string | null;
}

export interface DoctorProvider {
	id: string;
	label: string;
	models: { id: string; label: string }[];
}

export interface UnitRun {
	id: string;
	unit_id: string;
	factory_id: string;
	line_id: string;
	line_name: string;
	exit_id: string;
	model: string;
	status: RunStatus;
	paused: boolean;
	activity: string;
	turns: number;
	tool_calls: number;
	input_tokens: number;
	cache_read_tokens: number;
	cache_write_tokens: number;
	output_tokens: number;
	context_tokens: number;
	context_window: number;
	cost_usd: number | null;
	quota: RunQuota | null;
	error: string;
	started_at: string;
	ended_at: string | null;
}

export interface UnitRecord {
	id: string;
	unit_id: string;
	at: string;
	kind: RecordKind;
	actor: string;
	factory_id: string;
	line_id: string;
	node_id: string;
	from_line_id: string;
	from_state: UnitState;
	to_state: UnitState;
	text: string;
	usage: Usage | null;
}

export interface CreateUnitRequest {
	project_id: string;
	title: string;
	request?: string;
	branch?: string;
}

export interface UpdateUnitRequest {
	title?: string;
	request?: string;
	branch?: string;
}

export interface Handoff {
	factory_id: string;
	line_id: string;
}

export interface UnitWithHistory extends Unit {
	history: Handoff[];
}

export interface SendUnitRequest {
	factory_id: string;
	line_id: string;
}

export type SkillScope = 'personal' | 'project';

export interface LineSkill {
	id: string;
	name: string;
	description: string;
}

export type LineKind = 'workflow' | 'script' | 'agent' | 'router';

export type RouterMode = 'agent' | 'json';

export type RouterOp = 'equals' | 'not_equals' | 'contains' | 'exists' | 'missing' | 'greater' | 'less';

export interface RouteCondition {
	path: string;
	op: RouterOp;
	value: string;
}

export interface Route {
	name: string;
	when: string;
	condition: RouteCondition | null;
	to: string[];
	keep: string[];
}

export interface Router {
	mode: RouterMode;
	routes: Route[];
	otherwise: string[];
}

export type HarnessKind = 'claude_code' | 'codex' | 'gemini_cli';

export interface HarnessModel {
	id: string;
	label: string;
	note: string;
	cost: number;
	intelligence: number;
}

export interface HarnessInfo {
	id: HarnessKind;
	label: string;
	models: HarnessModel[];
}

export interface Spot {
	x: number;
	y: number;
}

export interface FactoryLine {
	at: Spot | null;
	automation_id: string;
	name: string;
	kind: LineKind;
	body: string;
	harness: HarnessKind | null;
	model: string;
	router: Router | null;
	next: string[];
	skills: LineSkill[] | null;
}

export interface LineRequest {
	x?: number;
	y?: number;
	id: string;
	kind: LineKind;
	name: string;
	body: string;
	harness: HarnessKind | '';
	model: string;
	router?: Router;
	next?: string[];
}

export interface Skill {
	id: string;
	project_id: string;
	name: string;
	description: string;
	instructions?: string;
	scope: SkillScope;
	owner: string;
	created_by: string;
	created_at: string;
	updated_at: string;
}

export interface SkillLine {
	factory_id: string;
	automation_id: string;
}

export interface SkillDetail extends Skill {
	instructions: string;
	lines: SkillLine[] | null;
}

export interface CreateSkillRequest {
	project_id: string;
	name: string;
	description: string;
	instructions: string;
	scope: SkillScope;
}

export interface UpdateSkillRequest {
	name?: string;
	description?: string;
	instructions?: string;
}

export interface UnitSkill extends Skill {
	enabled: boolean;
}

export type EntryKind = 'manual' | 'github' | 'linear' | 'notion' | 'sentry';

export type FormFieldKind = 'text' | 'long_text' | 'number' | 'choice' | 'image';

export interface FormField {
	key: string;
	label: string;
	kind: FormFieldKind;
	required: boolean;
	options: string[];
}

export interface EntryForm {
	fields: FormField[];
}

export interface FormUpload {
	name: string;
	type: string;
	data: string;
}

export interface UnitAttachment {
	id: string;
	unit_id: string;
	name: string;
	media_type: string;
	size: number;
	at: string;
}

export interface FactoryEntry {
	id: string;
	kind: EntryKind;
	name: string;
	line_id: string;
	detached: boolean;
	form: EntryForm | null;
	at: Spot | null;
}

export type ExitKind = 'message' | 'merge' | 'pull_request';

export interface FactoryExit {
	id: string;
	kind: ExitKind;
	name: string;
	line_ids: string[];
	detached: boolean;
	harness: HarnessKind | null;
	model: string;
	body: string;
	at: Spot | null;
}

export interface Factory {
	id: string;
	project_id: string;
	name: string;
	entries: FactoryEntry[] | null;
	exits: FactoryExit[] | null;
	lines: FactoryLine[] | null;
	created_by: string;
	created_at: string;
	updated_at: string;
}

export interface CreateFactoryRequest {
	project_id: string;
	name: string;
	lines: (string | LineRequest)[];
	entries?: EntryRequest[];
	exits?: ExitRequest[];
}

export interface EntryRequest {
	id?: string;
	kind: EntryKind;
	name: string;
	line_id: string;
	form?: FormField[];
	detached?: boolean;
	x?: number;
	y?: number;
}

export interface ExitRequest {
	body?: string;
	detached?: boolean;
	harness?: HarnessKind;
	model?: string;
	line_ids: string[];
	x?: number;
	y?: number;
	id?: string;
	kind: ExitKind;
	name: string;
}

export interface ReviseFactoryRequest {
	name: string;
	entries: EntryRequest[];
	exits: ExitRequest[];
	lines: (string | LineRequest)[];
}

export type WorkbenchAgent = 'copilot' | 'claude';

export type WorkbenchTerminalKind = 'shell' | WorkbenchAgent;

export type WorkbenchActivity = 'working' | 'waiting';

export interface WorkbenchTerminal {
	id: string;
	kind: WorkbenchTerminalKind;
	activity: WorkbenchActivity;
	command: string;
}

export interface ProjectCommandRequest {
	name: string;
	kind: WorkbenchTerminalKind;
	text: string;
}

export interface ProjectCommand extends ProjectCommandRequest {
	id: string;
	project_id: string;
	created_by: string;
	created_at: string;
	updated_at: string;
}

export interface WorkbenchKind {
	kind: WorkbenchTerminalKind;
	connected: boolean;
}

export interface WorkbenchTerminals {
	terminals: WorkbenchTerminal[];
	kinds: WorkbenchKind[];
}

export type WorkbenchSessionState =
	| 'starting'
	| 'cloning'
	| 'installing'
	| 'launching'
	| 'ready'
	| 'failed'
	| 'stopped';

export type WorkbenchSessionStep = 'boot' | 'clone' | 'install' | 'launch' | '';

export interface WorkbenchSession {
	id: string;
	unit_id: string;
	agent: WorkbenchAgent;
	purpose: 'work' | 'preview';
	state: WorkbenchSessionState;
	step: WorkbenchSessionStep;
	reason: string;
	sandbox_id: string;
	preview_port: number | null;
	preview_url: string;
	log: string;
	created_by: string;
	created_at: string;
	updated_at: string;
	ended_at: string | null;
}

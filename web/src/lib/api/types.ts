// Types matching the ForgeBox Go SDK (pkg/sdk/)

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

export interface Session {
	id: string;
	user_id: string;
	provider: string;
	model: string;
	created_at: string;
	updated_at: string;
}

export interface Message {
	role: 'user' | 'assistant' | 'system';
	content?: string;
	tool_calls?: ToolCall[];
	tool_results?: ToolResult[];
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

export type ProviderType =
	| 'anthropic'
	| 'anthropic-api'
	| 'anthropic-subscription'
	| 'openai'
	| 'ollama';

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

export interface ToolSchema {
	name: string;
	description: string;
	input_schema?: Record<string, unknown>;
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

export interface VMPoolStatus {
	pool_size: number;
	active_count: number;
}

export interface Team {
	id: string;
	name: string;
	members: string[];
	created_at: string;
}

export interface Workflow {
	id: string;
	name: string;
	description: string;
	prompt_template: string;
	provider?: string;
	model?: string;
	created_by: string;
	created_at: string;
	updated_at: string;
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

export interface CreateAutomationRequest {
	name: string;
	description?: string;
	sharing?: AutomationSharing;
	team_id?: string;
	trigger?: string;
	nodes?: string;
	edges?: string;
}

export interface UpdateAutomationRequest {
	name?: string;
	description?: string;
	sharing?: AutomationSharing;
	team_id?: string;
	trigger?: string;
	nodes?: string;
	edges?: string;
	enabled?: boolean;
}

export interface TokenUsage {
	user_id: string;
	provider: string;
	model: string;
	tokens_in: number;
	tokens_out: number;
	cost: number;
	period: string;
}

export type AgentSharing = 'personal' | 'team' | 'org';
export type AgentRole = 'worker' | 'orchestrator';

// Tools is stored as a JSON-encoded array on the wire (matches the backend
// AgentRecord schema). Helpers in client.ts marshal to/from string[] so
// dashboard code never sees the JSON encoding.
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
	tools?: string; // JSON-encoded string[]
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
	tools?: string; // JSON-encoded string[]
	sharing?: AgentSharing;
	team_id?: string;
}

export type AppStatus = 'draft' | 'deploying' | 'running' | 'stopped' | 'error';
export type AppSharing = 'personal' | 'team' | 'org';
export type AppTool = 'database' | 'api' | 'ai';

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

export interface UpdateAppRequest {
	name?: string;
	description?: string;
	sharing?: AppSharing;
	team_id?: string;
	status?: AppStatus;
	tools?: string;
	config?: string;
	url?: string;
	enabled?: boolean;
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

// --- Brain ---

export interface Brain {
	id: string;
	automation_id: string;
	embedding_provider?: string;
	embedding_model?: string;
	embedding_dimension: number;
	created_at: string;
	updated_at: string;
}

export interface BrainFile {
	id: string;
	brain_id: string;
	title: string;
	content: string;
	cluster_id?: number;
	created_at: string;
	updated_at: string;
	created_by: string;
}

export interface BrainFileWithMeta extends BrainFile {
	hashtags: string[];
	links: string[];
	score?: number;
}

export interface BrainLink {
	source_file_id: string;
	target_file_id: string;
}

export interface GraphCluster {
	id: number;
	color: string;
	label: string;
}

export interface GraphNode {
	file_id: string;
	title: string;
	x: number;
	y: number;
	cluster_id: number;
	hashtags: string[];
}

export interface BrainGraph {
	brain_id: string;
	clusters: GraphCluster[];
	nodes: GraphNode[];
	links: BrainLink[];
	computed_at: string;
}

export type DreamProposalStatus = 'pending' | 'approved' | 'rejected';

export interface DreamProposal {
	id: string;
	brain_id: string;
	snapshot?: string;
	changes: string;
	summary: string;
	status: DreamProposalStatus;
	created_at: string;
	resolved_at?: string;
	resolved_by?: string;
}

export interface DreamChange {
	action: 'create' | 'edit' | 'delete';
	file_id?: string;
	new_title?: string;
	new_content?: string;
	reason: string;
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

export interface Handoff {
	id: string;
	unit_id: string;
	direction: 'take' | 'send';
	user_id: string;
	at: string;
	factory_id: string;
	line_id: string;
	node_id: string;
	state: UnitState;
	reason: string;
}

export interface UnitWithHistory extends Unit {
	history: Handoff[] | null;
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

export interface SendUnitRequest {
	factory_id: string;
	line_id: string;
}

export interface FactoryLine {
	automation_id: string;
	name: string;
}

export interface Factory {
	id: string;
	project_id: string;
	name: string;
	lines: FactoryLine[] | null;
	created_by: string;
	created_at: string;
	updated_at: string;
}

export interface CreateFactoryRequest {
	project_id: string;
	name: string;
	lines: string[];
}

export type WorkbenchAgent = 'copilot';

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
	state: WorkbenchSessionState;
	step: WorkbenchSessionStep;
	reason: string;
	sandbox_id: string;
	preview_port: number | null;
	preview_url: string;
	created_by: string;
	created_at: string;
	updated_at: string;
	ended_at: string | null;
}

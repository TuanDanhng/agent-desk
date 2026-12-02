export interface ContextUsage { used: number; limit: number }
export interface QuotaWindow { label: string; remaining: number; resets_at: string | number | null }
export interface Project { id: string; name: string; path: string }
export interface Task { id: string; project_id: string; title: string; status: 'todo' | 'in_progress' | 'review' | 'done' }
export interface Session { id: string; name?: string | null; task_id: string; status: 'idle' | 'running' | 'waiting_approval' | 'interrupted' | 'failed'; engine_session_id: string | null; draft: string; created_at: string; engine_mode?: Engine; model?: string | null; effort?: string | null; provider_id?: string | null }
export interface Event { id: number; session_id: string; kind: string; payload: Record<string, any>; created_at: string }
export interface State { projects: Project[]; tasks: Task[]; sessions: Session[] }
export interface Review { baseline: string; current: string; diff: string; untracked: string[] }
export type Engine = 'cli' | 'claude' | 'agy' | 'codex' | 'provider' | 'demo';
export type ProviderRuntime = "codex" | "claude_cli";
interface RuntimeOptions { runtime?: ProviderRuntime; subagent_model?: string | null; context_tokens?: number | null }
export interface Provider extends RuntimeOptions { id: string; name: string; endpoint: string; model: string; key_configured: boolean }
export interface ProviderInput extends RuntimeOptions { id?: string; name: string; endpoint: string; model: string; api_key?: string }
export interface Providers { providers: Provider[]; protocol: 'responses' }
export interface Models { models: { id: string; name: string; effort_levels?: string[]; default_effort?: string | null; variant_effort?: boolean }[]; source: 'cli' | 'aliases' | 'documented'; error: string | null }
export interface CliStatus { installed: boolean; path: string | null; version: string | null; authenticated: boolean | null; auth_error: string | null }
// engine_available describes the optional API/SDK engine, not the local CLI.
export interface Health { version: string; engine_available: boolean }
export interface Settings { api_key_configured: boolean; bridge_installed: boolean; log_directory: string; credential_store: 'keyring' | 'environment'; keyring_available: boolean; legacy_key_file: boolean }

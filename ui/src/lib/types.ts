export interface Project { id: string; name: string; path: string }
export interface Task { id: string; project_id: string; title: string; status: 'todo' | 'in_progress' | 'review' | 'done' }
export interface Session { id: string; task_id: string; status: 'idle' | 'running' | 'waiting_approval' | 'interrupted' | 'failed'; engine_session_id: string | null; draft: string; created_at: string }
export interface Event { id: number; session_id: string; kind: string; payload: Record<string, any>; created_at: string }
export interface State { projects: Project[]; tasks: Task[]; sessions: Session[] }
export interface Review { baseline: string; current: string; diff: string; untracked: string[] }
export interface Health { version: string; engine_available: boolean }
export interface Settings { api_key_configured: boolean; bridge_installed: boolean; log_directory: string; credential_store: 'keyring' | 'environment'; keyring_available: boolean; legacy_key_file: boolean }

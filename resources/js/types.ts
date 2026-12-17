export type User = {
    login: string;
    name: string;
    avatar: string | null;
};

export type SharedProps = {
    name: string;
    status: string | null;
    user: User | null;
    errors: Record<string, string>;
};

export type EnvironmentStatus =
    | 'creating'
    | 'ready'
    | 'resetting'
    | 'redeploying'
    | 'saving'
    | 'restoring'
    | 'deleting'
    | 'deleted'
    | 'failed';

export type SiteLink = {
    key: string;
    url: string;
    domain: string;
    branch: string;
    branch_url: string | null;
    from: string;
    database: boolean;
};

export type EnvironmentSummary = {
    id: number;
    name: string;
    server: string;
    status: EnvironmentStatus;
    status_label: string;
    busy: boolean;
    sites: SiteLink[];
    created_by: string | null;
    created_at: string;
    deleted_at: string | null;
};

export type ProgressStep = {
    name: string;
    state: 'done' | 'working' | 'waiting' | 'failed';
    error: string | null;
};

export type HistoryEntry = {
    action: string;
    state: 'done' | 'working' | 'failed' | 'stopped';
    by: string | null;
    started_at: string;
    finished_at: string | null;
};

export type SavePoint = {
    id: number;
    label: string;
    created_at: string;
    created_by: string | null;
};

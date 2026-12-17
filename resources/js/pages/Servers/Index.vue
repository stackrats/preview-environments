<script setup lang="ts">
import { Head, router, usePoll } from '@inertiajs/vue3';
import { CircleAlert } from '@lucide/vue';
import { computed, watch } from 'vue';

import SetupProblems from '@/components/SetupProblems.vue';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Separator } from '@/components/ui/separator';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import AppLayout from '@/layouts/AppLayout.vue';
import { ago, when } from '@/lib/dates';

type Refresh = {
    status: 'running' | 'finished' | 'failed';
    step: string | null;
    snapshot: string | null;
    failure: string | null;
    started_at: string;
    finished_at: string | null;
};

type GoldenCopy = {
    schedule: string | null;
    cleaned: string;
    latest: Refresh | null;
};

type Server = {
    name: string;
    provider: string;
    domain: string;
    used: number;
    capacity: number;
    database: string;
    engine: string;
    lets_encrypt: boolean;
    is_default: boolean;
    golden_copy: GoldenCopy | null;
};

type Site = {
    key: string;
    repository: string;
    from: string;
    subdomain: string;
    database: boolean;
    redis: boolean;
    isolated: boolean;
};

const props = defineProps<{
    servers: Server[];
    sites: Site[];
    branch?: string;
    problems: string[];
    errors: Record<string, string>;
}>();

const refreshing = computed(() => props.servers.some((server) => server.golden_copy?.latest?.status === 'running'));
const { start, stop } = usePoll(5000, { only: ['servers'] }, { autoStart: false });

watch(refreshing, (running) => (running ? start() : stop()), { immediate: true });

function refresh(server: Server) {
    router.post(`/servers/${server.name}/refreshes`, {}, { preserveScroll: true });
}

const databaseLabels: Record<string, string> = {
    zfs: 'Instant copy of a cleaned database',
    empty: 'Empty database, filled by each deploy',
};
</script>

<template>
    <Head title="Lab servers" />
    <AppLayout>
        <SetupProblems :problems="problems" />

        <h1 class="mb-1 text-2xl font-semibold">Lab servers</h1>
        <p class="mb-6 text-sm text-muted-foreground">
            Where environments run. These settings come from the app's config file and can't be changed here.
        </p>

        <Alert v-if="errors.server" variant="destructive" class="mb-6">
            <CircleAlert class="size-4" />
            <AlertDescription>{{ errors.server }}</AlertDescription>
        </Alert>

        <div class="grid gap-4 md:grid-cols-2">
            <Card v-for="server in servers" :key="server.name">
                <CardHeader>
                    <CardTitle class="flex items-center gap-2">
                        {{ server.name }}
                        <Badge v-if="server.is_default" variant="secondary">Default</Badge>
                    </CardTitle>
                    <CardDescription>Sites live under {{ server.domain }}</CardDescription>
                </CardHeader>
                <CardContent>
                    <dl class="grid grid-cols-2 gap-y-2 text-sm">
                        <dt class="text-muted-foreground">In use</dt>
                        <dd>{{ server.used }} of {{ server.capacity }} environments</dd>
                        <dt class="text-muted-foreground">Hosting</dt>
                        <dd class="capitalize">{{ server.provider }}</dd>
                        <dt class="text-muted-foreground">Database</dt>
                        <dd>{{ databaseLabels[server.database] ?? server.database }}</dd>
                        <dt class="text-muted-foreground">Secure addresses</dt>
                        <dd>{{ server.lets_encrypt ? 'Yes, with a free certificate' : 'No' }}</dd>
                    </dl>

                    <template v-if="server.golden_copy">
                        <Separator class="my-4" />
                        <div class="mb-2 flex items-center justify-between gap-2">
                            <h3 class="text-sm font-medium">Copy of production</h3>
                            <Button
                                size="sm"
                                variant="outline"
                                :disabled="server.golden_copy.latest?.status === 'running'"
                                @click="refresh(server)"
                            >
                                Refresh now
                            </Button>
                        </div>
                        <dl class="grid grid-cols-2 gap-y-2 text-sm">
                            <dt class="text-muted-foreground">Refreshed</dt>
                            <dd>{{ server.golden_copy.schedule ?? 'Only when someone asks' }}</dd>
                            <dt class="text-muted-foreground">Personal data</dt>
                            <dd>{{ server.golden_copy.cleaned }}</dd>
                            <dt class="text-muted-foreground">Last refresh</dt>
                            <dd v-if="!server.golden_copy.latest">Not yet</dd>
                            <dd v-else-if="server.golden_copy.latest.status === 'running'">
                                <template v-if="server.golden_copy.latest.step">
                                    {{ server.golden_copy.latest.step }}, started
                                    {{ ago(server.golden_copy.latest.started_at) }}
                                </template>
                                <template v-else>Waiting to start</template>
                            </dd>
                            <dd v-else-if="server.golden_copy.latest.status === 'finished'">
                                {{ when(server.golden_copy.latest.finished_at) }}
                            </dd>
                            <dd v-else class="text-destructive">
                                Failed {{ ago(server.golden_copy.latest.finished_at) }}
                            </dd>
                        </dl>
                        <p
                            v-if="server.golden_copy.latest?.status === 'failed' && server.golden_copy.latest.failure"
                            class="mt-3 text-sm whitespace-pre-line text-destructive"
                        >
                            {{ server.golden_copy.latest.failure }}
                        </p>
                        <p class="mt-3 text-xs text-muted-foreground">
                            New environments and database resets use the newest copy. Existing environments keep theirs
                            until they're reset.
                        </p>
                    </template>
                </CardContent>
            </Card>
        </div>

        <Card v-if="sites.length" class="mt-6">
            <CardHeader>
                <CardTitle>Sites in every environment</CardTitle>
                <CardDescription v-if="branch">
                    Each environment gets a branch named <code class="rounded bg-muted px-1">{{ branch }}</code> in
                    every repository.
                </CardDescription>
            </CardHeader>
            <Table>
                <TableHeader>
                    <TableRow>
                        <TableHead>Site</TableHead>
                        <TableHead>Repository</TableHead>
                        <TableHead>Starts from</TableHead>
                        <TableHead>Address</TableHead>
                        <TableHead>Uses</TableHead>
                    </TableRow>
                </TableHeader>
                <TableBody>
                    <TableRow v-for="site in sites" :key="site.key">
                        <TableCell class="font-medium">{{ site.key }}</TableCell>
                        <TableCell>{{ site.repository }}</TableCell>
                        <TableCell>{{ site.from }}</TableCell>
                        <TableCell>{{ site.subdomain }}</TableCell>
                        <TableCell class="space-x-1">
                            <Badge v-if="site.database" variant="outline">Database</Badge>
                            <Badge v-if="site.redis" variant="outline">Redis</Badge>
                            <Badge v-if="site.isolated" variant="outline">Own user</Badge>
                        </TableCell>
                    </TableRow>
                </TableBody>
            </Table>
        </Card>
    </AppLayout>
</template>

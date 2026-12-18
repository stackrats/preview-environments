<script setup lang="ts">
import { Head, Link, usePoll } from '@inertiajs/vue3';
import { ExternalLink, Plus } from '@lucide/vue';
import type { EnvironmentSummary } from '@/types';

import SetupProblems from '@/components/SetupProblems.vue';
import StatusBadge from '@/components/StatusBadge.vue';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import AppLayout from '@/layouts/AppLayout.vue';
import { ago } from '@/lib/dates';

defineProps<{
    environments: EnvironmentSummary[];
    deleted: EnvironmentSummary[];
    problems: string[];
}>();

usePoll(5000, { only: ['environments', 'deleted'] });
</script>

<template>
    <Head title="Environments" />
    <AppLayout>
        <SetupProblems :problems="problems" />

        <div class="mb-6 flex items-center justify-between">
            <div>
                <h1 class="text-2xl font-semibold">Environments</h1>
                <p class="text-sm text-muted-foreground">
                    Each environment is a full copy of the app with its own sites, branches and database.
                </p>
            </div>
            <Button v-if="problems.length" disabled><Plus class="size-4" /> New environment</Button>
            <Button v-else as-child>
                <Link href="/environments/create"><Plus class="size-4" /> New environment</Link>
            </Button>
        </div>

        <Card v-if="environments.length === 0">
            <CardHeader>
                <CardTitle>No environments yet</CardTitle>
                <CardDescription>Create one to try out a branch without touching anyone else's work.</CardDescription>
            </CardHeader>
        </Card>

        <div class="grid gap-4">
            <Card v-for="environment in environments" :key="environment.id">
                <CardHeader class="flex flex-row items-start justify-between gap-4">
                    <div class="space-y-1">
                        <CardTitle>
                            <Link :href="`/environments/${environment.id}`" class="hover:underline">
                                {{ environment.name }}
                            </Link>
                        </CardTitle>
                        <CardDescription>
                            On {{ environment.server }} · created {{ ago(environment.created_at) }}
                            <template v-if="environment.created_by"> by {{ environment.created_by }}</template>
                        </CardDescription>
                    </div>
                    <StatusBadge :status="environment.status" :label="environment.status_label" />
                </CardHeader>
                <CardContent>
                    <ul class="flex flex-wrap gap-x-6 gap-y-2 text-sm">
                        <li v-for="site in environment.sites" :key="site.key">
                            <a
                                :href="site.url"
                                target="_blank"
                                rel="noopener"
                                class="inline-flex items-center gap-1 text-primary hover:underline"
                            >
                                {{ site.domain }} <ExternalLink class="size-3" />
                            </a>
                        </li>
                    </ul>
                </CardContent>
            </Card>
        </div>

        <div v-if="deleted.length" class="mt-10">
            <h2 class="mb-3 text-sm font-medium text-muted-foreground">Recently deleted</h2>
            <Card>
                <Table>
                    <TableHeader>
                        <TableRow>
                            <TableHead>Name</TableHead>
                            <TableHead>Server</TableHead>
                            <TableHead>Created by</TableHead>
                            <TableHead>Deleted</TableHead>
                        </TableRow>
                    </TableHeader>
                    <TableBody>
                        <TableRow v-for="environment in deleted" :key="environment.id">
                            <TableCell>
                                <Link :href="`/environments/${environment.id}`" class="hover:underline">
                                    {{ environment.name }}
                                </Link>
                            </TableCell>
                            <TableCell>{{ environment.server }}</TableCell>
                            <TableCell>{{ environment.created_by ?? 'Command line' }}</TableCell>
                            <TableCell>{{ ago(environment.deleted_at) }}</TableCell>
                        </TableRow>
                    </TableBody>
                </Table>
            </Card>
        </div>
    </AppLayout>
</template>

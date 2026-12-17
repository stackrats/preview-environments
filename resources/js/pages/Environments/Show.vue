<script setup lang="ts">
import { Head, Link, router, useForm, usePoll } from '@inertiajs/vue3';
import { CircleAlert, CircleCheck, CircleDashed, ExternalLink, GitBranch, Info, LoaderCircle } from '@lucide/vue';
import { ref, watch } from 'vue';

import type { EnvironmentSummary, HistoryEntry, ProgressStep, SavePoint } from '@/types';

import StatusBadge from '@/components/StatusBadge.vue';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
    AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import AppLayout from '@/layouts/AppLayout.vue';
import { ago, when } from '@/lib/dates';

const props = defineProps<{
    environment: EnvironmentSummary;
    failure: string | null;
    notice: string | null;
    own_users: string[];
    supports_save_points: boolean;
    progress: ProgressStep[];
    save_points: SavePoint[];
    history: HistoryEntry[];
    errors: Record<string, string>;
}>();

const deleteBranches = ref(false);
const removeUsers = ref(true);
const saveForm = useForm({ label: '' });
const base = `/environments/${props.environment.id}`;

const { start, stop } = usePoll(
    3000,
    { only: ['environment', 'failure', 'notice', 'progress', 'save_points', 'history'] },
    { autoStart: false },
);

watch(
    () => props.environment.busy,
    (busy) => (busy ? start() : stop()),
    { immediate: true },
);

function act(path: string) {
    router.post(path, {}, { preserveScroll: true });
}

function destroy() {
    router.delete(base, {
        data: { with_branches: deleteBranches.value, remove_users: removeUsers.value },
        preserveScroll: true,
    });
}

function save() {
    saveForm.post(`${base}/save-points`, { preserveScroll: true, onSuccess: () => saveForm.reset() });
}

const isActive = () => props.environment.status !== 'deleted';
</script>

<template>
    <Head :title="environment.name" />
    <AppLayout>
        <div class="mb-6 flex flex-wrap items-start justify-between gap-4">
            <div>
                <Link href="/" class="text-sm text-muted-foreground hover:text-foreground">← Environments</Link>
                <h1 class="mt-1 flex items-center gap-3 text-2xl font-semibold">
                    {{ environment.name }}
                    <StatusBadge :status="environment.status" :label="environment.status_label" />
                </h1>
                <p class="text-sm text-muted-foreground">
                    On {{ environment.server }} · created {{ ago(environment.created_at) }}
                    <template v-if="environment.created_by"> by {{ environment.created_by }}</template>
                </p>
            </div>

            <div v-if="isActive()" class="flex flex-wrap gap-2">
                <Button v-if="environment.status === 'failed'" @click="act(`${base}/retries`)">Try again</Button>
                <Button variant="outline" :disabled="environment.busy" @click="act(`${base}/deploys`)">
                    Redeploy
                </Button>

                <AlertDialog v-if="supports_save_points">
                    <AlertDialogTrigger as-child>
                        <Button variant="outline" :disabled="environment.busy">Reset database</Button>
                    </AlertDialogTrigger>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Reset the database?</AlertDialogTitle>
                            <AlertDialogDescription>
                                The database goes back to a fresh copy and the sites that use it are redeployed. Any
                                changes and save points in this environment are lost.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Cancel</AlertDialogCancel>
                            <AlertDialogAction @click="act(`${base}/reset`)">Reset database</AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>

                <AlertDialog>
                    <AlertDialogTrigger as-child>
                        <Button variant="destructive">Delete</Button>
                    </AlertDialogTrigger>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Delete {{ environment.name }}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                Its sites and database are removed. Branches are deleted too, unless they have work that
                                hasn't been merged.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <div class="flex items-center gap-2">
                            <Checkbox id="with-branches" v-model="deleteBranches" />
                            <Label for="with-branches">Delete branches even if they have unmerged work</Label>
                        </div>
                        <div v-if="own_users.length" class="flex items-center gap-2">
                            <Checkbox id="remove-users" v-model="removeUsers" />
                            <Label for="remove-users">
                                Remove the Linux {{ own_users.length === 1 ? 'user' : 'users' }} made for this
                                environment ({{ own_users.join(', ') }})
                            </Label>
                        </div>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Cancel</AlertDialogCancel>
                            <AlertDialogAction @click="destroy">Delete environment</AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            </div>
        </div>

        <Alert v-if="errors.environment" variant="destructive" class="mb-6">
            <CircleAlert class="size-4" />
            <AlertDescription>{{ errors.environment }}</AlertDescription>
        </Alert>

        <Alert v-if="failure && environment.status === 'failed'" variant="destructive" class="mb-6">
            <CircleAlert class="size-4" />
            <AlertTitle>Something went wrong</AlertTitle>
            <AlertDescription>
                <p>{{ failure }}</p>
                <p class="mt-2">Fix the cause, then press Try again. Steps that already finished won't run again.</p>
            </AlertDescription>
        </Alert>

        <Alert v-if="notice" class="mb-6">
            <Info class="size-4" />
            <AlertDescription>{{ notice }}</AlertDescription>
        </Alert>

        <div class="grid gap-6">
            <Card v-if="progress.length && (environment.busy || environment.status === 'failed')">
                <CardHeader>
                    <CardTitle>Progress</CardTitle>
                    <CardDescription>This page updates by itself.</CardDescription>
                </CardHeader>
                <CardContent>
                    <ol class="space-y-2 text-sm">
                        <li v-for="step in progress" :key="step.name" class="flex items-start gap-2">
                            <CircleCheck v-if="step.state === 'done'" class="mt-0.5 size-4 text-emerald-600" />
                            <CircleAlert v-else-if="step.state === 'failed'" class="mt-0.5 size-4 text-destructive" />
                            <CircleDashed v-else-if="step.state === 'waiting'" class="mt-0.5 size-4 animate-pulse" />
                            <LoaderCircle v-else class="mt-0.5 size-4 animate-spin" />
                            <div>
                                <span>{{ step.name }}</span>
                                <p v-if="step.error" class="text-destructive">{{ step.error }}</p>
                            </div>
                        </li>
                    </ol>
                </CardContent>
            </Card>

            <Card>
                <CardHeader>
                    <CardTitle>Sites</CardTitle>
                </CardHeader>
                <Table>
                    <TableHeader>
                        <TableRow>
                            <TableHead>Site</TableHead>
                            <TableHead>Address</TableHead>
                            <TableHead>Branch</TableHead>
                            <TableHead>Started from</TableHead>
                        </TableRow>
                    </TableHeader>
                    <TableBody>
                        <TableRow v-for="site in environment.sites" :key="site.key">
                            <TableCell class="font-medium">{{ site.key }}</TableCell>
                            <TableCell>
                                <a
                                    :href="site.url"
                                    target="_blank"
                                    rel="noopener"
                                    class="inline-flex items-center gap-1 text-primary hover:underline"
                                >
                                    {{ site.domain }} <ExternalLink class="size-3" />
                                </a>
                            </TableCell>
                            <TableCell>
                                <a
                                    v-if="site.branch_url"
                                    :href="site.branch_url"
                                    target="_blank"
                                    rel="noopener"
                                    class="inline-flex items-center gap-1 hover:underline"
                                >
                                    <GitBranch class="size-3" /> {{ site.branch }}
                                </a>
                                <span v-else>{{ site.branch }}</span>
                            </TableCell>
                            <TableCell class="text-muted-foreground">{{ site.from }}</TableCell>
                        </TableRow>
                    </TableBody>
                </Table>
            </Card>

            <Card v-if="supports_save_points && isActive()">
                <CardHeader>
                    <CardTitle>Save points</CardTitle>
                    <CardDescription>
                        Save the database as it is now, and go back to it later. Going back removes any newer save
                        points.
                    </CardDescription>
                </CardHeader>
                <CardContent class="space-y-4">
                    <form class="flex gap-2" @submit.prevent="save">
                        <Input v-model="saveForm.label" placeholder="What's in it? (optional)" class="max-w-sm" />
                        <Button type="submit" variant="outline" :disabled="environment.busy || saveForm.processing">
                            Save the database
                        </Button>
                    </form>
                    <p v-if="save_points.length === 0" class="text-sm text-muted-foreground">No save points yet.</p>
                    <ul class="divide-y">
                        <li v-for="point in save_points" :key="point.id" class="flex items-center justify-between py-2">
                            <div>
                                <p class="text-sm font-medium">{{ point.label }}</p>
                                <p class="text-xs text-muted-foreground">
                                    {{ when(point.created_at) }}
                                    <template v-if="point.created_by"> by {{ point.created_by }}</template>
                                </p>
                            </div>
                            <div class="flex gap-2">
                                <Button
                                    size="sm"
                                    variant="outline"
                                    :disabled="environment.busy"
                                    @click="act(`/save-points/${point.id}/restore`)"
                                >
                                    Go back to this
                                </Button>
                                <Button
                                    size="sm"
                                    variant="ghost"
                                    :disabled="environment.busy"
                                    @click="router.delete(`/save-points/${point.id}`, { preserveScroll: true })"
                                >
                                    Remove
                                </Button>
                            </div>
                        </li>
                    </ul>
                </CardContent>
            </Card>

            <Card v-if="history.length">
                <CardHeader>
                    <CardTitle>History</CardTitle>
                </CardHeader>
                <Table>
                    <TableBody>
                        <TableRow v-for="entry in history" :key="entry.started_at + entry.action">
                            <TableCell class="font-medium">{{ entry.action }}</TableCell>
                            <TableCell class="text-muted-foreground">{{ entry.by ?? 'Command line' }}</TableCell>
                            <TableCell class="text-muted-foreground">{{ when(entry.started_at) }}</TableCell>
                            <TableCell class="text-right">
                                <span v-if="entry.state === 'failed'" class="text-destructive">Didn't finish</span>
                                <span v-else-if="entry.state === 'stopped'" class="text-muted-foreground">Stopped</span>
                                <span v-else-if="entry.state === 'working'">In progress</span>
                                <span v-else class="text-muted-foreground">Done</span>
                            </TableCell>
                        </TableRow>
                    </TableBody>
                </Table>
            </Card>
        </div>
    </AppLayout>
</template>

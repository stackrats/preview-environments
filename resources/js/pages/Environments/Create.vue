<script setup lang="ts">
import { Head, Link, useForm } from '@inertiajs/vue3';
import { computed } from 'vue';

import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import AppLayout from '@/layouts/AppLayout.vue';

type Server = { name: string; domain: string; used: number; capacity: number };
type Site = { key: string; repository: string; from: string };

const props = defineProps<{
    servers: Server[];
    sites: Site[];
    default_server: string;
    branch: string;
}>();

const form = useForm({
    name: '',
    server: props.default_server,
    from: Object.fromEntries(props.sites.map((site) => [site.key, site.from])) as Record<string, string>,
});

const selectedServer = computed(() => props.servers.find((server) => server.name === form.server));
const isFull = computed(() => !!selectedServer.value && selectedServer.value.used >= selectedServer.value.capacity);
const branchName = computed(() => props.branch.replace('{name}', form.name || 'name').replace('{site}', 'site'));

function submit() {
    form.transform((data) => ({ ...data, name: data.name.trim().toLowerCase() })).post('/environments');
}
</script>

<template>
    <Head title="New environment" />
    <AppLayout>
        <form class="mx-auto max-w-2xl" @submit.prevent="submit">
            <Card>
                <CardHeader>
                    <CardTitle>New environment</CardTitle>
                    <CardDescription>
                        You'll get your own copy of every site, a fresh copy of the database and your own branches to
                        push to.
                    </CardDescription>
                </CardHeader>
                <CardContent class="space-y-6">
                    <div class="space-y-2">
                        <Label for="name">Name</Label>
                        <Input id="name" v-model="form.name" placeholder="e.g. invoices" autocomplete="off" autofocus />
                        <p class="text-xs text-muted-foreground">
                            Lowercase letters, numbers and dashes. Your branches will be called
                            <code class="rounded bg-muted px-1">{{ branchName }}</code>.
                        </p>
                        <p v-if="form.errors.name" class="text-sm text-destructive">{{ form.errors.name }}</p>
                    </div>

                    <div v-if="servers.length > 1" class="space-y-2">
                        <Label for="server">Lab server</Label>
                        <Select v-model="form.server">
                            <SelectTrigger id="server" class="w-full"><SelectValue /></SelectTrigger>
                            <SelectContent>
                                <SelectItem v-for="server in servers" :key="server.name" :value="server.name">
                                    {{ server.name }} ({{ server.used }} of {{ server.capacity }} in use)
                                </SelectItem>
                            </SelectContent>
                        </Select>
                        <p v-if="form.errors.server" class="text-sm text-destructive">{{ form.errors.server }}</p>
                    </div>
                    <p v-else-if="selectedServer" class="text-sm text-muted-foreground">
                        {{ selectedServer.used }} of {{ selectedServer.capacity }} environments are in use on
                        {{ selectedServer.name }}.
                    </p>

                    <div class="space-y-3">
                        <div>
                            <h3 class="text-sm font-medium">Start from</h3>
                            <p class="text-xs text-muted-foreground">
                                The branch each site's new branch is made from. Leave these as they are unless you're
                                testing a feature branch.
                            </p>
                        </div>
                        <div v-for="site in sites" :key="site.key" class="grid grid-cols-3 items-center gap-3">
                            <Label :for="`from-${site.key}`" class="truncate" :title="site.repository">
                                {{ site.key }}
                            </Label>
                            <div class="col-span-2">
                                <Input :id="`from-${site.key}`" v-model="form.from[site.key]" />
                                <p v-if="form.errors[`from.${site.key}`]" class="mt-1 text-sm text-destructive">
                                    {{ form.errors[`from.${site.key}`] }}
                                </p>
                            </div>
                        </div>
                    </div>
                </CardContent>
                <CardFooter class="justify-end gap-2">
                    <Button variant="ghost" as-child><Link href="/">Cancel</Link></Button>
                    <Button type="submit" :disabled="form.processing || isFull">Create environment</Button>
                </CardFooter>
            </Card>
        </form>
    </AppLayout>
</template>

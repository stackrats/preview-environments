<script setup lang="ts">
import { Head, usePage } from '@inertiajs/vue3';
import { LogIn } from '@lucide/vue';

import type { SharedProps } from '@/types';

import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';

const page = usePage<SharedProps>();
</script>

<template>
    <Head title="Sign in" />
    <div class="flex min-h-screen items-center justify-center bg-muted/30 px-6">
        <Card class="w-full max-w-sm">
            <CardHeader>
                <CardTitle>{{ page.props.name }}</CardTitle>
                <CardDescription>Sign in to create and manage copies of the app for testing.</CardDescription>
            </CardHeader>
            <CardContent class="space-y-4">
                <Alert v-if="page.props.status">
                    <AlertDescription>{{ page.props.status }}</AlertDescription>
                </Alert>
                <Button as="a" href="/auth/github/redirect" class="w-full">
                    <LogIn class="size-4" /> Continue with GitHub
                </Button>
            </CardContent>
        </Card>
    </div>
</template>

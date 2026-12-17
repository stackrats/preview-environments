<script setup lang="ts">
import { Head, Link } from '@inertiajs/vue3';

defineProps<{
    error: {
        status: number;
        message: string;
    };
}>();
</script>

<template>
    <Head :title="String(error.status)" />
    <div class="flex min-h-screen flex-col items-center justify-center gap-4 bg-muted/30 px-6">
        <main class="flex items-center gap-4 text-muted-foreground">
            <span class="border-r pr-4 text-lg font-medium text-foreground">{{ error.status }}</span>
            <p class="text-sm">{{ error.message }}</p>
        </main>
        <Link href="/" class="text-sm text-primary hover:underline">Back to environments</Link>
    </div>
</template>

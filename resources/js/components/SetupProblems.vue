<script setup lang="ts">
import { TriangleAlert } from '@lucide/vue';

import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';

defineProps<{ problems: string[] }>();
</script>

<template>
    <Alert v-if="problems.length" variant="destructive" class="mb-6">
        <TriangleAlert class="size-4" />
        <AlertTitle>The settings need fixing before environments can be created</AlertTitle>
        <AlertDescription>
            <ul class="mt-2 list-disc space-y-1 pl-4">
                <li v-for="problem in problems" :key="problem">{{ problem }}</li>
            </ul>
        </AlertDescription>
    </Alert>
</template>

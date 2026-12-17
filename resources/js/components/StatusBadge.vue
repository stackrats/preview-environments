<script setup lang="ts">
import { computed } from 'vue';

import type { EnvironmentStatus } from '@/types';

import { Badge } from '@/components/ui/badge';

const props = defineProps<{
    status: EnvironmentStatus;
    label: string;
}>();

const variant = computed(() => {
    switch (props.status) {
        case 'ready':
            return 'default';
        case 'failed':
            return 'destructive';
        case 'deleted':
            return 'outline';
        default:
            return 'secondary';
    }
});
</script>

<template>
    <Badge :variant="variant">{{ label }}</Badge>
</template>

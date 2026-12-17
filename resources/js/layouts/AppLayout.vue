<script setup lang="ts">
import { Link, router, usePage } from '@inertiajs/vue3';
import { LogOut, Server } from '@lucide/vue';
import { watch } from 'vue';
import { toast } from 'vue-sonner';

import type { SharedProps } from '@/types';

import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Toaster } from '@/components/ui/sonner';

const page = usePage<SharedProps>();

watch(
    () => page.props.status,
    (status) => {
        if (status) {
            toast(status);
        }
    },
    { immediate: true },
);

function signOut() {
    router.post('/logout');
}
</script>

<template>
    <div class="min-h-screen bg-muted/30">
        <header class="border-b bg-background">
            <div class="mx-auto flex h-14 max-w-5xl items-center gap-6 px-6">
                <Link href="/" class="font-semibold">{{ page.props.name }}</Link>
                <nav class="flex items-center gap-4 text-sm text-muted-foreground">
                    <Link href="/" class="hover:text-foreground">Environments</Link>
                    <Link href="/servers" class="hover:text-foreground">Lab servers</Link>
                </nav>
                <div class="ml-auto">
                    <DropdownMenu v-if="page.props.user">
                        <DropdownMenuTrigger as-child>
                            <Button variant="ghost" size="sm" class="gap-2">
                                <Avatar class="size-6">
                                    <AvatarImage v-if="page.props.user.avatar" :src="page.props.user.avatar" />
                                    <AvatarFallback>{{
                                        page.props.user.login.slice(0, 2).toUpperCase()
                                    }}</AvatarFallback>
                                </Avatar>
                                {{ page.props.user.login }}
                            </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                            <DropdownMenuLabel>{{ page.props.user.name }}</DropdownMenuLabel>
                            <DropdownMenuSeparator />
                            <DropdownMenuItem as-child>
                                <Link href="/servers" class="flex w-full items-center gap-2">
                                    <Server class="size-4" /> Lab servers
                                </Link>
                            </DropdownMenuItem>
                            <DropdownMenuItem @select="signOut"> <LogOut class="size-4" /> Sign out </DropdownMenuItem>
                        </DropdownMenuContent>
                    </DropdownMenu>
                </div>
            </div>
        </header>
        <main class="mx-auto max-w-5xl px-6 py-8">
            <slot />
        </main>
        <Toaster />
    </div>
</template>

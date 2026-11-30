<script setup lang="ts">
    // The bakawatch logo and name, linking home. The global header and the room
    // header both render it, so the brand looks the same on every page.
    import logoSvg from '../../../assets/favicon.svg';
</script>

<template>
    <router-link
        to="/"
        class="flex items-center gap-2 text-sm font-semibold tracking-tight text-foreground"
        data-testid="site-brand"
    >
        <img :src="logoSvg" alt="" width="24" height="24" class="size-6">
        bakawatch
    </router-link>
</template>

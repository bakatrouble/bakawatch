// Admin page: users table + all-rooms list. // Site admins only (router guard + /api/me siteRole):
anyone else sees // the not-allowed message instead of the tables.
<script setup lang="ts">
    import { onMounted, ref } from 'vue';
    import AdminRooms from '../components/admin/AdminRooms.vue';
    import AdminUsers from '../components/admin/AdminUsers.vue';
    import LoadingRows from '../components/common/LoadingRows.vue';
    import { useSession } from '../composables/useSession';

    const { session, fetchMe } = useSession();
    const checked = ref(false);

    onMounted(() => {
        void fetchMe().finally(() => {
            checked.value = true;
        });
    });
</script>

<template>
    <main class="admin-page">
        <section class="pt-16 sm:pt-20">
            <h1 class="text-3xl font-bold tracking-tight" data-testid="admin-heading">Admin</h1>
            <p class="mt-2 text-sm text-muted-foreground">
                Manage users and rooms across this site.
            </p>
        </section>
        <template v-if="checked && session.role === 'admin'">
            <admin-users />
            <admin-rooms />
        </template>
        <p v-else-if="checked" class="text-sm text-red-400">
            Not allowed: this page is for site admins only.
        </p>
        <loading-rows v-else label="Loading admin" :rows="4" row-class="h-10" />
    </main>
</template>

<style scoped>
    @reference "../style.css";

    .admin-page {
        @apply mx-auto flex max-w-3xl flex-col gap-4 px-4 pb-16;
    }
</style>

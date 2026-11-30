// Shows an error message as a toast instead of inline text. Each time the message
// goes from empty to a text, one toast opens. The owner clears the message when the
// next action starts, so a repeat of the same error shows again.

import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';
import { watch } from 'vue';

export function useErrorToast(message: () => string, title = 'Error'): void {
    const toasts = useRoomToast();
    watch(message, (text) => {
        if (text !== '') {
            toasts.error(title, text);
        }
    });
}

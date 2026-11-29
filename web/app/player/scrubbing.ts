// True while the viewer holds the time slider. Seeks made during a scrub are not
// reported one by one; the player reports the final position once, when the scrub
// ends (see RoomPlayer).
import { ref } from 'vue';

export const scrubbing = ref(false);

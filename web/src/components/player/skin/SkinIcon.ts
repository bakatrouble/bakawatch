// SkinIcon: the skin's icons, drawn with the Lucide icon set (@lucide/vue) that the
// rest of the app already uses. Callers keep passing the same icon names.

import {
    Airplay,
    Captions,
    CaptionsOff,
    Cast,
    Check,
    ChevronRight,
    Gauge,
    Languages,
    LoaderCircle,
    Maximize,
    Minimize,
    Pause,
    PictureInPicture,
    PictureInPicture2,
    Play,
    RotateCcw,
    RotateCw,
    Settings,
    SlidersHorizontal,
    Type,
    Volume1,
    Volume2,
    VolumeX,
} from '@lucide/vue';
import { type Component, defineComponent, h } from 'vue';

const ICONS: Record<string, Component> = {
    'airplay-enter': Airplay,
    'airplay-exit': Airplay,
    'captions-off': CaptionsOff,
    'captions-on': Captions,
    'cast-enter': Cast,
    'cast-exit': Cast,
    check: Check,
    chevron: ChevronRight,
    'fullscreen-enter': Maximize,
    'fullscreen-exit': Minimize,
    gear: Settings,
    pause: Pause,
    'pip-enter': PictureInPicture2,
    'pip-exit': PictureInPicture,
    play: Play,
    restart: RotateCcw,
    seek: RotateCw,
    speech: Languages,
    speed: Gauge,
    spinner: LoaderCircle,
    switches: SlidersHorizontal,
    type: Type,
    'volume-high': Volume2,
    'volume-low': Volume1,
    'volume-off': VolumeX,
};

export default defineComponent({
    name: 'SkinIcon',
    props: {
        name: { type: String, required: true },
    },
    setup(props) {
        return () => {
            const icon = ICONS[props.name];
            return h(
                'span',
                { class: 'skin-icon block max-w-full', 'aria-hidden': 'true' },
                icon ? [h(icon, { class: 'block h-full w-full' })] : [],
            );
        };
    },
});

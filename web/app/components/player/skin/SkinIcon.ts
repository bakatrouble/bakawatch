// SkinIcon: the skin's icons, drawn with Lucide components. Callers keep passing
// the same icon names.

import {
    Captions,
    CaseSensitive,
    Cast,
    Check,
    ChevronRight,
    ClosedCaption,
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
    VolumeOff,
} from '@lucide/vue';
import { type Component, defineComponent, h } from 'vue';

const ICONS: Record<string, Component> = {
    'captions-off': Captions,
    'captions-on': ClosedCaption,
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
    'volume-off': VolumeOff,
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

// SkinIcon: inline SVG icons from the packaged icon set (same paths the
// packaged skin renders via media-icon). No custom elements involved.

import {
    airPlayEnterIcon,
    airPlayExitIcon,
    captionsOffIcon,
    captionsOnIcon,
    castEnterIcon,
    castExitIcon,
    checkIcon,
    chevronIcon,
    fullscreenEnterIcon,
    fullscreenExitIcon,
    gearIcon,
    pauseIcon,
    pipEnterIcon,
    pipExitIcon,
    playIcon,
    restartIcon,
    seekIcon,
    speechIcon,
    speedIcon,
    spinnerIcon,
    switchesIcon,
    volumeHighIcon,
    volumeLowIcon,
    volumeOffIcon,
} from '@videojs/html/icons';
import { defineComponent, h } from 'vue';

const ICONS: Record<string, string> = {
    'airplay-enter': airPlayEnterIcon,
    'airplay-exit': airPlayExitIcon,
    'captions-off': captionsOffIcon,
    'captions-on': captionsOnIcon,
    'cast-enter': castEnterIcon,
    'cast-exit': castExitIcon,
    check: checkIcon,
    chevron: chevronIcon,
    'fullscreen-enter': fullscreenEnterIcon,
    'fullscreen-exit': fullscreenExitIcon,
    gear: gearIcon,
    pause: pauseIcon,
    'pip-enter': pipEnterIcon,
    'pip-exit': pipExitIcon,
    play: playIcon,
    restart: restartIcon,
    seek: seekIcon,
    speech: speechIcon,
    speed: speedIcon,
    spinner: spinnerIcon,
    switches: switchesIcon,
    'volume-high': volumeHighIcon,
    'volume-low': volumeLowIcon,
    'volume-off': volumeOffIcon,
};

export default defineComponent({
    name: 'SkinIcon',
    props: {
        name: { type: String, required: true },
    },
    setup(props) {
        return () =>
            h('span', {
                class: 'skin-icon block max-w-full [&>svg]:block [&>svg]:h-full [&>svg]:w-full',
                'aria-hidden': 'true',
                innerHTML: ICONS[props.name] ?? '',
            });
    },
});

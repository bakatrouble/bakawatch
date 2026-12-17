const HEX = /^#?(?<value>[0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;

// Red, green and blue of a #rgb, #rrggbb or #rrggbbaa colour (the alpha byte is ignored).
// Anything else reads as white.
export function hexToRgb(hex: string): [number, number, number] {
    const match = HEX.exec(hex.trim());
    if (!match) {
        return [255, 255, 255];
    }
    const { value: captured = '' } = match.groups ?? {};
    const digits =
        captured.length === 3 ? [...captured].map((char) => char + char).join('') : captured;
    const rgbValue = Number.parseInt(digits.slice(0, 6), 16);
    return [(rgbValue >> 16) & 255, (rgbValue >> 8) & 255, rgbValue & 255];
}

// Alpha of a #rrggbbaa colour, 0 to 1. A colour without an alpha byte (#rgb, #rrggbb) is opaque: 1.
// Surrounding spaces are ignored, as in hexToRgb.
export function hexToAlpha(hex: string): number {
    const value = HEX.exec(hex.trim())?.groups?.value ?? '';
    if (value.length !== 8) {
        return 1;
    }
    return Number.parseInt(value.slice(6, 8), 16) / 255;
}

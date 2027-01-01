package app.clippond.keyboard.look

// These look the same by day and by night.

// One colour fades into another, and shows through the keys.

internal val DAWN = Colors(
    background = color(0xFFE3CC),
    lower = color(0xFBC9D6),
    key = 0xB8FFFFFF.toInt(),
    other = 0x59FFFFFF,
    pressed = color(0xF0A5B4),
    ink = color(0x3A1A22),
    quiet = color(0x7A4350),
    accent = color(0xB23A5B),
    onAccent = color(0xFFFFFF),
)

internal val SKY = Colors(
    background = color(0xCFE6FB),
    lower = color(0xD9D3F7),
    key = 0xB8FFFFFF.toInt(),
    other = 0x59FFFFFF,
    pressed = color(0xA9B8EC),
    ink = color(0x171F3A),
    quiet = color(0x47527C),
    accent = color(0x3F55B8),
    onAccent = color(0xFFFFFF),
)

internal val MEADOW = Colors(
    background = color(0xE9F2C8),
    lower = color(0xBFE5D3),
    key = 0xB8FFFFFF.toInt(),
    other = 0x59FFFFFF,
    pressed = color(0x8FCBAE),
    ink = color(0x14281F),
    quiet = color(0x3F6152),
    accent = color(0x1E7150),
    onAccent = color(0xFFFFFF),
)

/** The sky after sunset, seen through the keys. */
internal val DUSK = Colors(
    background = color(0x231F4A),
    lower = color(0x642847),
    key = 0x20FFFFFF,
    other = 0x10FFFFFF,
    pressed = color(0x8D6AA6),
    ink = color(0xFFF6F0),
    quiet = color(0xD9C6DC),
    accent = color(0xFFB38A),
    onAccent = color(0x3A1420),
)

internal val LAGOON = Colors(
    background = color(0x0A3E4A),
    lower = color(0x06202E),
    key = 0x1FFFFFFF,
    other = 0x33000000,
    pressed = color(0x2F8591),
    ink = color(0xECFBFA),
    quiet = color(0xA5D0D2),
    accent = color(0x6CE5D0),
    onAccent = color(0x04302C),
)

internal val MIDNIGHT = Colors(
    background = color(0x18264A),
    lower = color(0x080C18),
    key = 0x1FFFFFFF,
    other = 0x10FFFFFF,
    pressed = color(0x4A6096),
    ink = color(0xEFF3FC),
    quiet = color(0xAAB8D6),
    accent = color(0x9CBCFF),
    onAccent = color(0x0B1A3A),
)

// Themes with a character of their own.

internal val MOSS = Colors(
    background = color(0x1A231B),
    key = color(0x2B382B),
    other = color(0x212C22),
    pressed = color(0x4F6448),
    ink = color(0xEDF1E0),
    quiet = color(0xAAB79C),
    accent = color(0xD3DE6E),
    onAccent = color(0x23290A),
    style = KeyStyle(corner = 9),
)

internal val CANDY = Colors(
    background = color(0xFFD3E2),
    key = color(0xFFF7FA),
    other = color(0xFFB4CE),
    pressed = color(0xFF8DB4),
    ink = color(0x5B0F35),
    quiet = color(0x96446B),
    accent = color(0xC4145F),
    onAccent = color(0xFFFFFF),
    style = KeyStyle(corner = 24, weight = Weight.MEDIUM),
)

/** Ink on a page, without keys around the letters. */
internal val PAPER = Colors(
    background = color(0xF4EEE1),
    key = color(0xF4EEE1),
    other = color(0xF4EEE1),
    pressed = color(0xDCD0B8),
    ink = color(0x2A241C),
    quiet = color(0x75684F),
    accent = color(0xA63D24),
    onAccent = color(0xFFFFFF),
    style = KeyStyle(corner = 4, font = KeyFont.SERIF),
)

/** Round black keys that go down. */
internal val TYPEWRITER = Colors(
    background = color(0xCFC6B4),
    key = color(0x25221E),
    other = color(0x56493B),
    pressed = color(0x3F3A33),
    ink = color(0xF6EFDF),
    quiet = color(0xBBB09B),
    accent = color(0x8E2B1F),
    onAccent = color(0xFFF4EA),
    icons = color(0x4A4236),
    style = KeyStyle(corner = 28, gap = 4, depth = 3, font = KeyFont.SERIF),
)

/** An old green screen. */
internal val TERMINAL = Colors(
    background = color(0x050B07),
    key = color(0x050B07),
    other = color(0x0C1A11),
    pressed = color(0x1E5230),
    ink = color(0x8DF5A8),
    quiet = color(0x57B374),
    accent = color(0x8DF5A8),
    onAccent = color(0x062410),
    outline = color(0x1D4A2C),
    style = KeyStyle(corner = 1, outline = 1, roundEnter = false, font = KeyFont.TYPEWRITER),
)

internal val SUNNY = Colors(
    background = color(0xFFC928),
    key = color(0xFFDF7A),
    other = color(0xF2B200),
    pressed = color(0xD99400),
    ink = color(0x231A00),
    quiet = color(0x5E4800),
    accent = color(0x231A00),
    onAccent = color(0xFFD23F),
    style = KeyStyle(corner = 3, gap = 4, weight = Weight.MEDIUM),
)

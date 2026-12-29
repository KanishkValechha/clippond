package app.clippond.keyboard.settings

import androidx.compose.ui.graphics.Color
import app.clippond.R
import app.clippond.keyboard.look.shown

/** What is on each page. Pages that aren't here draw themselves. */
val allSettings: Map<KeyboardPage, List<Group>> = mapOf(
    KeyboardPage.LANGUAGES to listOf(
        Group(null, Own(R.string.set_your_languages, alsoCalled = R.string.find_languages) { now, act ->
            YourLanguages(now, act)
        }),
        Group(
            null,
            Toggle(
                R.string.set_mix_languages, KeyboardSettings::mixLanguages, { copy(mixLanguages = it) },
                note = R.string.set_mix_languages_note,
                alsoCalled = R.string.find_mix_languages,
                works = { it.languages.size > 1 },
            ),
        ),
    ),
    KeyboardPage.LOOK to listOf(
        Group(
            R.string.set_group_colours,
            Choice(
                R.string.set_theme, Theme.entries, Theme::label, KeyboardSettings::theme, { copy(theme = it) },
                alsoCalled = R.string.find_theme,
            ),
            Choice(
                R.string.set_accent, Accent.entries, Accent::label, KeyboardSettings::accent, { copy(accent = it) },
                colour = { accent, dark -> Color(accent.shown(dark)) },
                alsoCalled = R.string.find_accent,
                works = { it.theme != Theme.WALLPAPER && it.theme != Theme.CONTRAST },
            ),
            Own(R.string.set_photo, alsoCalled = R.string.find_photo) { now, act -> PhotoSetting(now, act) },
            Slide(
                R.string.set_photo_dim, 0..90, 10, KeyboardSettings::photoDim, { copy(photoDim = it) },
                note = R.string.set_photo_dim_note,
                works = KeyboardSettings::photo,
            ),
        ),
        Group(
            R.string.set_group_size,
            Choice(
                R.string.set_shape, Shape.entries, Shape::label, KeyboardSettings::shape, { copy(shape = it) },
                alsoCalled = R.string.find_shape,
            ),
            Slide(
                R.string.set_height, 70..140, 5, KeyboardSettings::height, { copy(height = it) },
                alsoCalled = R.string.find_height,
            ),
            Slide(
                R.string.set_bottom_gap, 0..48, 4, KeyboardSettings::bottomGap, { copy(bottomGap = it) },
                Slide.Measure.DP, lowest = R.string.set_none,
                note = R.string.set_bottom_gap_note,
            ),
            Slide(
                R.string.set_text_size, 80..150, 5, KeyboardSettings::textSize, { copy(textSize = it) },
                alsoCalled = R.string.find_text_size,
            ),
        ),
        Group(
            R.string.set_group_keys,
            Toggle(R.string.set_number_row, KeyboardSettings::numberRow, { copy(numberRow = it) }),
            Toggle(
                R.string.set_hints, KeyboardSettings::hints, { copy(hints = it) },
                note = R.string.set_hints_note,
            ),
            Toggle(
                R.string.set_key_borders, KeyboardSettings::keyBorders, { copy(keyBorders = it) },
                alsoCalled = R.string.find_key_borders,
            ),
        ),
    ),
    KeyboardPage.TYPING to listOf(
        Group(
            R.string.set_group_words,
            Toggle(
                R.string.set_suggestions, KeyboardSettings::suggestions, { copy(suggestions = it) },
                alsoCalled = R.string.find_suggestions,
            ),
            Toggle(
                R.string.set_next_words, KeyboardSettings::nextWords, { copy(nextWords = it) },
                works = KeyboardSettings::suggestions,
            ),
            Toggle(
                R.string.set_autocorrect, KeyboardSettings::autocorrect, { copy(autocorrect = it) },
                note = R.string.set_autocorrect_note,
                alsoCalled = R.string.find_autocorrect,
            ),
        ),
        Group(
            R.string.set_group_swipe,
            Toggle(
                R.string.set_swipe, KeyboardSettings::swipe, { copy(swipe = it) },
                note = R.string.set_swipe_note,
                alsoCalled = R.string.find_swipe,
            ),
            Toggle(
                R.string.set_swipe_trail, KeyboardSettings::swipeTrail, { copy(swipeTrail = it) },
                works = KeyboardSettings::swipe,
            ),
        ),
        Group(
            R.string.set_group_automatic,
            Toggle(
                R.string.set_capitals, KeyboardSettings::capitals, { copy(capitals = it) },
                alsoCalled = R.string.find_capitals,
            ),
            Toggle(
                R.string.set_double_space, KeyboardSettings::doubleSpace, { copy(doubleSpace = it) },
                alsoCalled = R.string.find_double_space,
            ),
            Toggle(
                R.string.set_space_after_word, KeyboardSettings::spaceAfterWord, { copy(spaceAfterWord = it) },
            ),
            Own(
                R.string.set_shortcuts, R.string.set_shortcuts_note, R.string.find_shortcuts,
            ) { _, act -> PageLink(KeyboardPage.SHORTCUTS, R.string.set_shortcuts_note, act) },
        ),
    ),
    KeyboardPage.TOUCH to listOf(
        Group(
            R.string.set_group_feel,
            Toggle(
                R.string.set_vibration, KeyboardSettings::vibration, { copy(vibration = it) },
                alsoCalled = R.string.find_vibration,
            ),
            Slide(
                R.string.set_vibration_strength, 0..100, 10,
                KeyboardSettings::vibrationStrength, { copy(vibrationStrength = it) },
                lowest = R.string.set_as_phone,
                works = KeyboardSettings::vibration,
            ),
            Toggle(
                R.string.set_sound, KeyboardSettings::sound, { copy(sound = it) },
                alsoCalled = R.string.find_sound,
            ),
            Slide(
                R.string.set_sound_volume, 10..100, 10, KeyboardSettings::soundVolume, { copy(soundVolume = it) },
                works = KeyboardSettings::sound,
            ),
            Toggle(
                R.string.set_popup, KeyboardSettings::popup, { copy(popup = it) },
                note = R.string.set_popup_note,
            ),
        ),
        Group(
            R.string.set_group_gestures,
            Slide(
                R.string.set_long_press, 150..700, 50, KeyboardSettings::longPressMs, { copy(longPressMs = it) },
                Slide.Measure.MILLISECONDS,
                note = R.string.set_long_press_note,
                alsoCalled = R.string.find_long_press,
            ),
            Choice(
                R.string.set_hold_space, HoldSpace.entries, HoldSpace::label,
                KeyboardSettings::holdSpace, { copy(holdSpace = it) },
                note = R.string.set_hold_space_note,
                alsoCalled = R.string.find_hold_space,
            ),
            Toggle(
                R.string.set_slide_on_space, KeyboardSettings::slideOnSpace, { copy(slideOnSpace = it) },
                note = R.string.set_slide_on_space_note,
            ),
            Toggle(
                R.string.set_slide_on_delete, KeyboardSettings::slideOnDelete, { copy(slideOnDelete = it) },
                note = R.string.set_slide_on_delete_note,
            ),
        ),
    ),
    KeyboardPage.TOOLBAR to listOf(
        Group(null, Own(R.string.set_tools, alsoCalled = R.string.find_tools) { now, act -> Tools(now, act) }),
    ),
    KeyboardPage.CLIPBOARD to listOf(
        Group(
            null,
            Toggle(
                R.string.set_send_copies, KeyboardSettings::sendCopies, { copy(sendCopies = it) },
                note = R.string.set_send_copies_note,
                alsoCalled = R.string.find_send_copies,
            ),
            Toggle(
                R.string.set_offer_copied, KeyboardSettings::offerCopied, { copy(offerCopied = it) },
                note = R.string.set_offer_copied_note,
            ),
        ),
        Group(
            R.string.set_group_history,
            Toggle(
                R.string.set_keep_clips, KeyboardSettings::keepClips, { copy(keepClips = it) },
                note = R.string.set_keep_clips_note,
                alsoCalled = R.string.find_keep_clips,
            ),
            Toggle(
                R.string.set_keep_images, KeyboardSettings::keepImages, { copy(keepImages = it) },
                alsoCalled = R.string.find_keep_images,
                works = KeyboardSettings::keepClips,
            ),
            Choice(
                R.string.set_keep_for, KeepFor.entries, KeepFor::label,
                KeyboardSettings::keepFor, { copy(keepFor = it) },
                note = R.string.set_keep_for_note,
                works = KeyboardSettings::keepClips,
            ),
            Own(R.string.set_erase_clips, alsoCalled = R.string.find_erase) { _, act ->
                EraseRow(
                    R.string.set_erase_clips, R.string.set_erase_clips_question, R.string.set_erase_clips_text,
                    act.eraseClips,
                )
            },
        ),
    ),
    KeyboardPage.EMOJI to listOf(
        Group(
            null,
            Choice(
                R.string.set_skin_tone, (0..5).toList(), ::skinToneLabel,
                KeyboardSettings::skinTone, { copy(skinTone = it) },
                colour = { tone, _ -> skinTonePatch(tone) },
            ),
            Slide(R.string.set_emoji_size, 80..150, 10, KeyboardSettings::emojiSize, { copy(emojiSize = it) }),
            Toggle(
                R.string.set_emoji_key, KeyboardSettings::emojiKey, { copy(emojiKey = it) },
                note = R.string.set_emoji_key_note,
            ),
        ),
    ),
    KeyboardPage.PRIVACY to listOf(
        Group(null, Own(R.string.set_what_stays, alsoCalled = R.string.find_what_stays) { _, _ -> WhatStays() }),
        Group(
            null,
            Toggle(
                R.string.set_private, KeyboardSettings::private, { copy(private = it) },
                note = R.string.set_private_note,
                alsoCalled = R.string.find_private,
            ),
            Toggle(
                R.string.set_learn, KeyboardSettings::learn, { copy(learn = it) },
                note = R.string.set_learn_note,
                alsoCalled = R.string.find_learn,
                works = { !it.private },
            ),
            Own(R.string.set_learned_words, alsoCalled = R.string.find_learn) { _, act ->
                PageLink(KeyboardPage.LEARNED_WORDS, null, act)
            },
            Own(R.string.set_erase_learned, alsoCalled = R.string.find_erase) { _, act ->
                EraseRow(
                    R.string.set_erase_learned, R.string.set_erase_learned_question, R.string.set_erase_learned_text,
                    act.forgetAll,
                )
            },
        ),
    ),
)

private val Theme.label get() = when (this) {
    Theme.SYSTEM -> R.string.set_theme_system
    Theme.LIGHT -> R.string.set_theme_light
    Theme.DARK -> R.string.set_theme_dark
    Theme.BLACK -> R.string.set_theme_black
    Theme.WALLPAPER -> R.string.set_theme_wallpaper
    Theme.CONTRAST -> R.string.set_theme_contrast
}

private val Accent.label get() = when (this) {
    Accent.BLUE -> R.string.set_accent_blue
    Accent.TEAL -> R.string.set_accent_teal
    Accent.GREEN -> R.string.set_accent_green
    Accent.ORANGE -> R.string.set_accent_orange
    Accent.PINK -> R.string.set_accent_pink
    Accent.PURPLE -> R.string.set_accent_purple
    Accent.GREY -> R.string.set_accent_grey
}

private val Shape.label get() = when (this) {
    Shape.FULL -> R.string.set_shape_full
    Shape.LEFT -> R.string.set_shape_left
    Shape.RIGHT -> R.string.set_shape_right
    Shape.SPLIT -> R.string.set_shape_split
    Shape.FLOATING -> R.string.set_shape_floating
}

private val HoldSpace.label get() = when (this) {
    HoldSpace.CURSOR -> R.string.set_hold_space_cursor
    HoldSpace.LANGUAGES -> R.string.set_hold_space_languages
    HoldSpace.SPACE -> R.string.set_hold_space_space
}

private val KeepFor.label get() = when (this) {
    KeepFor.HOUR -> R.string.set_keep_hour
    KeepFor.DAY -> R.string.set_keep_day
    KeepFor.WEEK -> R.string.set_keep_week
    KeepFor.MONTH -> R.string.set_keep_month
    KeepFor.ALWAYS -> R.string.set_keep_always
}

private fun skinToneLabel(tone: Int) = when (tone) {
    0 -> R.string.set_skin_yellow
    1 -> R.string.set_skin_light
    2 -> R.string.set_skin_medium_light
    3 -> R.string.set_skin_medium
    4 -> R.string.set_skin_medium_dark
    else -> R.string.set_skin_dark
}

private fun skinTonePatch(tone: Int) = when (tone) {
    0 -> Color(0xFFFFCC33)
    1 -> Color(0xFFF7DBC3)
    2 -> Color(0xFFE3BC95)
    3 -> Color(0xFFC08F68)
    4 -> Color(0xFF9B6644)
    else -> Color(0xFF5A453B)
}

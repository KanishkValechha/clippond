package app.clippond.keyboard.settings

import android.content.Context
import android.content.Intent
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import app.clippond.MainActivity
import app.clippond.R

/** The pages of the keyboard's settings. Those with an icon are on the main page. */
enum class KeyboardPage(
    @param:StringRes val title: Int,
    @param:DrawableRes val icon: Int? = null,
    /** What is on it, for the main page. */
    @param:StringRes val note: Int? = null,
) {
    LANGUAGES(R.string.set_languages, R.drawable.ic_set_languages),
    LOOK(R.string.set_look, R.drawable.ic_set_look, R.string.set_look_note),
    TYPING(R.string.set_typing, R.drawable.ic_set_typing, R.string.set_typing_note),
    TOUCH(R.string.set_touch, R.drawable.ic_set_touch, R.string.set_touch_note),
    TOOLBAR(R.string.set_toolbar, R.drawable.ic_set_toolbar, R.string.set_toolbar_note),
    CLIPBOARD(R.string.set_clipboard, R.drawable.ic_set_clipboard, R.string.set_clipboard_note),
    EMOJI(R.string.set_emoji, R.drawable.ic_set_emoji, R.string.set_emoji_note),
    PRIVACY(R.string.set_privacy, R.drawable.ic_set_privacy, R.string.set_privacy_note),

    THEMES(R.string.theme_title),
    EDIT_THEME(R.string.theme_edit),
    ADD_LANGUAGE(R.string.set_add_language),
    SHORTCUTS(R.string.set_shortcuts),
    LEARNED_WORDS(R.string.set_learned_words),
}

/** Opens the keyboard's settings from outside the app's own screens. Null is the main page. */
fun keyboardSettingsIntent(context: Context, page: KeyboardPage? = null): Intent =
    Intent(context, MainActivity::class.java)
        .putExtra(PAGE, page?.name.orEmpty())
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

/** Whether this comes from [keyboardSettingsIntent], and the page it asks for. */
internal fun Intent.asksForKeyboardSettings() = hasExtra(PAGE)

internal fun Intent.keyboardPage() = KeyboardPage.entries.find { it.name == getStringExtra(PAGE) }

private const val PAGE = "app.clippond.KEYBOARD_PAGE"

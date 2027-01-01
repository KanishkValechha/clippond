package app.clippond.keyboard.settings

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.clippond.R
import app.clippond.keyboard.themes.ThemeEditor
import app.clippond.keyboard.themes.ThemeGallery
import app.clippond.ui.Card
import app.clippond.ui.Heading
import app.clippond.ui.IconAction
import app.clippond.ui.Offer
import app.clippond.ui.Quiet
import app.clippond.ui.SecondButton

/** The main page: a search over everything, and the pages. */
@Composable
fun KeyboardSettingsScreen(now: KeyboardSettings, inUse: Boolean, act: PageActions, onBack: () -> Unit) {
    var query by rememberSaveable { mutableStateOf("") }
    SettingsFrame(stringResource(R.string.set_keyboard), onBack) {
        Scrolling {
            SearchField(query) { query = it }
            if (query.isBlank()) {
                if (!inUse) Card {
                    val text = stringResource(R.string.set_not_in_use_text)
                    Offer(R.string.set_not_in_use, text, R.string.setup_start, act.setUp)
                }
                Pages(now, act)
                TryIt(inUse)
                Reset(act)
            } else {
                Found(query, now, act)
            }
        }
    }
}

/** One of the pages. */
@Composable
fun KeyboardPageScreen(
    page: KeyboardPage,
    now: KeyboardSettings,
    inUse: Boolean,
    act: PageActions,
    onBack: () -> Unit,
) {
    // It has buttons of its own at the top.
    if (page == KeyboardPage.EDIT_THEME) return ThemeEditor(now, inUse, act, onBack)
    SettingsFrame(stringResource(page.title), onBack) {
        when (page) {
            KeyboardPage.THEMES -> ThemeGallery(now, act)
            KeyboardPage.ADD_LANGUAGE -> Scrolling { MoreLanguages(now, act, onBack) }
            KeyboardPage.LEARNED_WORDS -> LearnedWordsList(act)
            KeyboardPage.SHORTCUTS -> Scrolling {
                Shortcuts(now, act)
                TryIt(inUse)
            }
            else -> {
                if (page == KeyboardPage.LOOK) Preview { act.preview(now, null) }
                Scrolling {
                    allSettings.getValue(page).forEach { GroupCard(it, now, act) }
                    TryIt(inUse)
                }
            }
        }
    }
}

@Composable
private fun SearchField(query: String, onQuery: (String) -> Unit) {
    OutlinedTextField(
        query,
        onQuery,
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.set_search)) },
        leadingIcon = { Icon(painterResource(R.drawable.ic_set_search), null) },
        trailingIcon = {
            if (query.isNotEmpty()) IconAction(R.drawable.ic_tool_close, R.string.set_search_clear) { onQuery("") }
        },
        singleLine = true,
    )
}

@Composable
private fun Pages(now: KeyboardSettings, act: PageActions) {
    Card {
        KeyboardPage.entries.filter { it.icon != null }.forEachIndexed { i, page ->
            if (i > 0) HorizontalDivider()
            val note = when (page) {
                KeyboardPage.LANGUAGES -> now.languages.joinToString { it.ownName }
                else -> page.note?.let { stringResource(it) }
            }
            PageRow(stringResource(page.title), note, page.icon) { act.open(page) }
        }
    }
}

/** The settings themselves, so that they can be changed at once. */
@Composable
private fun Found(query: String, now: KeyboardSettings, act: PageActions) {
    val resources = LocalResources.current
    val found = remember(query, resources) { search(query, resources::getString) }
    if (found.isEmpty()) {
        Quiet(stringResource(R.string.set_search_nothing), Modifier.semantics { liveRegion = LiveRegionMode.Polite })
    }
    found.forEach { (page, settings) ->
        Heading(stringResource(page.title))
        Card {
            settings.forEachIndexed { i, setting ->
                if (i > 0) HorizontalDivider()
                if (setting is Own) {
                    PageRow(stringResource(setting.name), setting.note?.let { stringResource(it) }) { act.open(page) }
                } else {
                    SettingRow(setting, now, act)
                }
            }
        }
    }
}

@Composable
private fun Reset(act: PageActions) {
    var asks by rememberSaveable { mutableStateOf(false) }
    SecondButton(stringResource(R.string.set_reset)) { asks = true }
    if (asks) Question(R.string.set_reset_question, R.string.set_reset_text, R.string.set_reset_yes, { asks = false }) {
        asks = false
        act.reset()
    }
}

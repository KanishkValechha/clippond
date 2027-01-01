package app.clippond.keyboard.settings

import android.os.LocaleList
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.keys.Arrangement
import app.clippond.keyboard.keys.Language
import app.clippond.ui.Card
import app.clippond.ui.Quiet

@Composable
fun YourLanguages(now: KeyboardSettings, act: PageActions) {
    ReorderList(
        now.languages,
        name = { it.ownName },
        onMove = { language, by -> act.change { copy(languages = languages.moved(language, by)) } },
        onRemove = { gone: Language -> act.change { copy(languages = languages - gone) } }
            .takeIf { now.languages.size > 1 },
    ) { language ->
        if (!language.hasWords) Quiet(stringResource(R.string.set_no_words))
        ArrangementMenu(language, now.arrangements[language] ?: language.usual) {
            act.change { copy(arrangements = arrangements + (language to it)) }
        }
    }
    HorizontalDivider()
    PageRow(stringResource(R.string.set_add_language), null) { act.open(KeyboardPage.ADD_LANGUAGE) }
}

/** Where the letters are. Nothing to choose for a language with a single arrangement. */
@Composable
private fun ArrangementMenu(language: Language, chosen: Arrangement, onChoose: (Arrangement) -> Unit) {
    if (language.arrangements.size == 1) return
    var open by remember { mutableStateOf(false) }
    val description = stringResource(R.string.set_arrangement, language.ownName, chosen.label)
    Box {
        TextButton(
            { open = true },
            Modifier.semantics { contentDescription = description },
            contentPadding = PaddingValues(vertical = 8.dp),
        ) {
            Text(chosen.label)
            Icon(painterResource(R.drawable.ic_expand), null)
        }
        DropdownMenu(open, { open = false }) {
            language.arrangements.forEach { arrangement ->
                DropdownMenuItem(
                    { Text(arrangement.label) },
                    {
                        open = false
                        onChoose(arrangement)
                    },
                )
            }
        }
    }
}

@Composable
fun MoreLanguages(now: KeyboardSettings, act: PageActions, onDone: () -> Unit) {
    Card {
        moreLanguages(now.languages, LocaleList.getDefault()).forEachIndexed { i, language ->
            if (i > 0) HorizontalDivider()
            val note = if (language.hasWords) null else stringResource(R.string.set_no_words)
            PageRow(language.ownName, note, end = R.drawable.ic_set_add) {
                act.change { copy(languages = languages + language) }
                onDone()
            }
        }
    }
}

/** Those that aren't `chosen` yet. In India, many look for Hinglish. */
internal fun moreLanguages(chosen: List<Language>, phone: LocaleList): List<Language> {
    val more = Language.entries - chosen.toSet()
    val inIndia = List(phone.size()) { phone[it] }.any { it.country == "IN" }
    return if (inIndia) more.sortedByDescending { it == Language.HINGLISH } else more
}

package app.clippond.keyboard.settings

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.keyboard.bar.icon
import app.clippond.keyboard.bar.label
import app.clippond.ui.Heading

/** The buttons on the bar above the keys in their order, and those that can be added. */
@Composable
fun Tools(now: KeyboardSettings, act: PageActions) {
    ReorderList(
        now.tools,
        name = { stringResource(it.label) },
        onMove = { tool, by -> act.change { copy(tools = tools.moved(tool, by)) } },
        onRemove = { act.change { copy(tools = tools - it) } },
        icon = { it.icon },
    )
    val hidden = Tool.entries - now.tools.toSet()
    if (hidden.isEmpty()) return
    HorizontalDivider()
    Column(Modifier.padding(start = 16.dp, top = 24.dp, bottom = 8.dp)) {
        Heading(stringResource(R.string.set_tools_hidden))
    }
    hidden.forEach { tool ->
        PageRow(stringResource(tool.label), null, tool.icon, R.drawable.ic_set_add) {
            act.change { copy(tools = tools + tool) }
        }
    }
}

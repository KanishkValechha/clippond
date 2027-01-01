package app.clippond.keyboard.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.clippond.R
import app.clippond.ui.IconAction
import kotlin.math.roundToInt

/** Like `Page`, but the content decides how it scrolls, so that something can stay above it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsFrame(
    title: String,
    onBack: () -> Unit,
    actions: @Composable RowScope.() -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    // The bar has room for one line.
    val large = LocalDensity.current.fontScale > 1.4f
    Scaffold(
        topBar = {
            TopAppBar(
                title = { if (!large) Text(title, Modifier.semantics { heading() }) },
                navigationIcon = { IconAction(R.drawable.ic_back, R.string.back, onBack) },
                actions = actions,
            )
        },
    ) { insets ->
        Box(
            Modifier.padding(insets).consumeWindowInsets(insets).imePadding().fillMaxSize(),
            Alignment.TopCenter,
        ) {
            Column(Modifier.widthIn(max = 600.dp).padding(horizontal = 16.dp)) {
                if (large) {
                    Text(
                        title,
                        Modifier.padding(bottom = 16.dp).semantics { heading() },
                        style = MaterialTheme.typography.titleLarge,
                    )
                }
                content()
            }
        }
    }
}

@Composable
fun ColumnScope.Scrolling(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp),
        Arrangement.spacedBy(16.dp),
        content = content,
    )
}

/**
 * Stays above the settings, unless the window is too low for both. While somebody
 * types, the real keyboard shows it better.
 */
@Composable
fun Preview(preview: @Composable () -> Unit) {
    val density = LocalDensity.current
    val window = with(density) { LocalWindowInfo.current.containerSize.height.toDp() }
    if (window < 480.dp || WindowInsets.ime.getBottom(density) > 0) return
    val description = stringResource(R.string.set_preview)
    Box(
        Modifier
            .padding(bottom = 16.dp)
            .fillMaxWidth()
            .noTallerThan(window * 0.4f)
            .clip(RoundedCornerShape(20.dp))
            .clearAndSetSemantics { contentDescription = description },
        Alignment.BottomCenter,
    ) {
        preview()
    }
}

/** Makes something taller smaller as a whole, so that nothing of it is cut off. */
private fun Modifier.noTallerThan(limit: Dp) = layout { content, room ->
    val whole = content.measure(room)
    val scale = (limit.toPx() / whole.height).coerceAtMost(1f)
    layout(whole.width, (whole.height * scale).roundToInt()) {
        whole.placeWithLayer(0, 0) {
            scaleX = scale
            scaleY = scale
            transformOrigin = TransformOrigin(0.5f, 0f)
        }
    }
}

/** What is typed here goes nowhere. */
@Composable
fun TryIt(inUse: Boolean) {
    var typed by rememberSaveable { mutableStateOf("") }
    OutlinedTextField(
        typed,
        { typed = it },
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.set_try_it)) },
        supportingText = if (inUse) null else ({ Text(stringResource(R.string.set_try_it_other)) }),
    )
}

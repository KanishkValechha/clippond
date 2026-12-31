package app.clippond.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.EnterExitState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.clippond.R

@Composable fun words() = Words(LocalResources.current)

/** Between the parts of a page */
val PageGap = Arrangement.spacedBy(16.dp)

/** A title, a way back if there is one, and content that scrolls. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Page(
    title: String,
    onBack: (() -> Unit)? = null,
    action: @Composable () -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    val large = hasLargeText()
    Scaffold(
        topBar = {
            TopAppBar(
                // The bar has room for one line.
                title = { if (!large) Text(title, Modifier.semantics { heading() }) },
                navigationIcon = { if (onBack != null) IconAction(R.drawable.ic_back, R.string.back, onBack) },
                actions = { action() },
            )
        },
    ) { insets ->
        Column(
            Modifier
                .padding(insets)
                .consumeWindowInsets(insets)
                .imePadding()
                .fillMaxSize()
                .verticalScroll(rememberScrollState()),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(
                Modifier
                    .widthIn(max = 600.dp)
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp)
                    .padding(bottom = 24.dp),
                verticalArrangement = PageGap,
            ) {
                if (large) {
                    Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
                }
                content()
            }
        }
    }
}

@Composable
fun IconAction(@DrawableRes icon: Int, label: Int, onClick: () -> Unit) {
    IconButton(onClick) { Icon(painterResource(icon), stringResource(label)) }
}

@Composable
fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Surface(
        modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Column(content = content)
    }
}

/**
 * Cards that come, change and go. The old ones fade into the new ones, and what is below moves along. Nothing happens
 * as long as `kind` is the same.
 *
 * A gap follows, unless there is nothing. So this belongs right above what stays, in a column without gaps.
 */
@Composable
fun <T> Changing(now: T, kind: (T) -> Any?, content: @Composable (T) -> Unit) {
    AnimatedContent(now, transitionSpec = { fadeIn() togetherWith fadeOut() }, contentKey = kind) {
        // A second tap on a card that is fading out would do its work twice.
        val goes = transition.targetState != EnterExitState.Visible
        Column(Modifier.fillMaxWidth().ignoreTouches(goes).gapBelow(), PageGap) { content(it) }
    }
}

/** For the whole of it, buttons and scrolling included. */
fun Modifier.ignoreTouches(yes: Boolean) = if (!yes) this else pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
    }
}

private fun Modifier.gapBelow() = layout { content, room ->
    val placed = content.measure(room)
    val gap = if (placed.height == 0) 0 else PageGap.spacing.roundToPx()
    layout(placed.width, placed.height + gap) { placed.place(0, 0) }
}

@Composable
fun Heading(text: String) {
    Text(
        text,
        Modifier.semantics { heading() },
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** Text that says less than what stands above it. */
@Composable
fun Quiet(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier, MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
}

@Composable
fun MainButton(text: String, enabled: Boolean = true, onClick: () -> Unit) {
    Button(onClick, Modifier.fillMaxWidth().heightIn(min = 52.dp), enabled) { Text(text) }
}

@Composable
fun SecondButton(text: String, onClick: () -> Unit) {
    FilledTonalButton(onClick, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text(text) }
}

/** Something to turn on or look at. The button goes below if the letters are large. */
@Composable
fun Offer(title: Int, text: String, button: Int, onClick: () -> Unit) {
    val words = @Composable {
        Text(stringResource(title))
        Quiet(text)
    }
    val label = stringResource(button)
    val press = @Composable { modifier: Modifier -> SmallButton(label, modifier.about(label, title), onClick) }
    if (hasLargeText()) {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp)) {
            words()
            press(Modifier.align(Alignment.End))
        }
    } else {
        Row(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) { words() }
            press(Modifier)
        }
    }
}

@Composable
fun hasLargeText() = LocalDensity.current.fontScale > 1.4f

/** For TalkBack, when a button alone doesn't say what it is about. */
@Composable
fun Modifier.about(button: String, subject: Int): Modifier {
    val whole = "$button: ${stringResource(subject)}"
    return semantics { contentDescription = whole }
}

/** One that shares its line with something else. */
@Composable
fun SmallButton(text: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    FilledTonalButton(onClick, modifier.heightIn(min = 48.dp)) { Text(text) }
}

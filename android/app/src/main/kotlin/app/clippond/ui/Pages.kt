package app.clippond.ui

import android.animation.ValueAnimator
import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.AnimatedContentTransitionScope.SlideDirection
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.togetherWith
import androidx.compose.animation.unveilIn
import androidx.compose.animation.veilOut
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.IntOffset
import androidx.navigation3.runtime.NavEntry
import androidx.navigation3.runtime.NavEntryDecorator
import androidx.navigation3.runtime.NavKey
import androidx.navigation3.runtime.rememberSaveableStateHolderNavEntryDecorator
import androidx.navigation3.scene.Scene
import androidx.navigation3.ui.LocalNavAnimatedContentScope
import androidx.navigation3.ui.NavDisplay

/** Shows the last page of the stack. A new one slides in over the one before, and slides out the same way. */
@Composable
fun Pages(stack: List<NavKey>, onBack: () -> Unit, page: (NavKey) -> NavEntry<NavKey>) {
    val focus = LocalFocusManager.current
    // Or the keyboard of a page stays until that page has slid out.
    LaunchedEffect(stack.last()) { focus.clearFocus() }
    NavDisplay(
        stack,
        onBack = onBack,
        entryDecorators = listOf(
            rememberSaveableStateHolderNavEntryDecorator(),
            remember { NavEntryDecorator { IgnoresTouchesWhileMoving(it) } },
        ),
        transitionSpec = { slide() },
        popTransitionSpec = { slide() },
        // The finger decides how far it is, so nothing may ease it.
        predictivePopTransitionSpec = { slide(LinearEasing) },
        entryProvider = page,
    )
}

private const val SLIDE_MS = 300

/** The page below moves by this part of the width, and lies in the shade. */
private const val BELOW = 4
private val Shade = Color.Black.copy(alpha = 0.2f)

/**
 * The two stacks decide which way it goes, and not which of the specs above is asked: a page that turns around halfway
 * still asks the one from before.
 */
private fun AnimatedContentTransitionScope<Scene<NavKey>>.slide(easing: Easing = FastOutSlowInEasing): ContentTransform {
    // Android's setting ends a movement at once, but not one that follows the finger.
    if (!ValueAnimator.areAnimatorsEnabled()) return EnterTransition.None togetherWith ExitTransition.None
    val offset = tween<IntOffset>(SLIDE_MS, easing = easing)
    val shade = tween<Color>(SLIDE_MS, easing = easing)
    return if (initialState.isAbove(targetState)) {
        slideIntoContainer(SlideDirection.End, offset) { it / BELOW } + unveilIn(shade, Shade) togetherWith
            slideOutOfContainer(SlideDirection.End, offset)
    } else {
        slideIntoContainer(SlideDirection.Start, offset) togetherWith
            slideOutOfContainer(SlideDirection.Start, offset) { it / BELOW } + veilOut(shade, Shade)
    }
}

/** Whether one only has to go back to get to the other. A page can also be in both stacks at different places. */
private fun Scene<NavKey>.isAbove(other: Scene<NavKey>): Boolean {
    val stack = (other.previousEntries + other.entries).map { it.contentKey }
    return previousEntries.map { it.contentKey }.take(stack.size) == stack
}

/** The second tap of two quick ones would hit whatever is just sliding by. */
@Composable
private fun IgnoresTouchesWhileMoving(page: NavEntry<NavKey>) {
    val movement = LocalNavAnimatedContentScope.current.transition
    val moves = movement.currentState != movement.targetState
    Box(if (moves) Modifier.pointerInput(Unit) { ignoreTouches() } else Modifier) { page.Content() }
}

private suspend fun PointerInputScope.ignoreTouches() {
    awaitPointerEventScope {
        while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
    }
}

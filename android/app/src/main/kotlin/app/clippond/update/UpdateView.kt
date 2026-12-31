package app.clippond.update

import app.clippond.rust.UpdateFound
import app.clippond.rust.UpdateState

/** What a screen shows about new versions. */
data class UpdateView(
    val state: UpdateState,
    /** Android lets this app install others, and so itself. */
    val mayInstall: Boolean,
    val doing: Doing = Doing.Nothing,
    /** Another version ran here before this one. */
    val wasUpdated: Boolean = false,
) {
    /** Whether new versions are fetched and installed without being asked. */
    val comesByItself get() = state.allowed && state.byItself && mayInstall && state.offer?.byHand != true
}

sealed interface Doing {
    data object Nothing : Doing

    // These two only if the user asked for it.
    data object Looking : Doing
    data class Looked(val found: UpdateFound) : Doing
    data class NotLooked(val why: Trouble) : Doing

    data class Fetching(val percent: Int) : Doing

    /** All is there, and a clip is still on its way. */
    data object Waiting : Doing

    /** It is up to Android now. */
    data object Installing : Doing
    data class Failed(val why: Trouble) : Doing

    val isWork get() = this == Looking || this is Fetching || this == Waiting || this == Installing
}

/** Why it didn't work. `passes` if it is up to the network, and may work a little later. */
enum class Trouble(val passes: Boolean = false) {
    /** The server can't be reached. */
    OFFLINE(passes = true),

    /** It has no answer, or a strange one. */
    SERVER(passes = true),

    /** It stopped halfway. */
    CUT_OFF(passes = true),

    /** What came isn't what we signed. */
    NOT_OURS,

    /** Most likely the phone is full. */
    DISK,

    /** Android or the maker of the phone doesn't want it. */
    NOT_ALLOWED,

    /** Android can't replace this version with that one. */
    BROKEN,
}

class UpdateFailed(val why: Trouble) : Exception()

/** What to do without being asked. */
data class Plan(val fetch: Boolean, val install: Boolean, val tell: Boolean) {
    companion object {
        /**
         * `isHere` if the version that is offered has been fetched, and `gaveUp` if that or the installation has failed
         * since we last looked. It would fail again.
         */
        fun of(view: UpdateView, isHere: Boolean, gaveUp: Boolean): Plan {
            val offered = view.state.offer != null
            val byItself = view.comesByItself && !gaveUp
            return Plan(
                fetch = offered && byItself && !isHere,
                install = offered && byItself && isHere,
                // Whoever has skipped it knows of it.
                tell = view.state.offer?.byHand == false && !byItself && view.state.allowed,
            )
        }
    }
}

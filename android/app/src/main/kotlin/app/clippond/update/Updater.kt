package app.clippond.update

import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.os.PowerManager
import androidx.core.content.edit
import app.clippond.BuildConfig
import app.clippond.rust.UpdateException
import app.clippond.rust.UpdateOffer
import app.clippond.rust.Updates
import app.clippond.rust.openUpdates
import app.clippond.rust.updateLimit
import app.clippond.sync.SyncEngine
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Looks for new versions, brings them in and has Android install them. Rust decides when to look and what to believe,
 * and [UpdateJobs] does all that nobody asked for.
 */
class Updater(private val context: Context, private val engine: SyncEngine, private val scope: CoroutineScope) {
    private val _view = MutableStateFlow<UpdateView?>(null)

    /** Null if this build has nothing to do with updates. */
    val view = _view.asStateFlow()

    private val opened = CompletableDeferred<Updates?>()
    private val turn = Mutex()
    private val installer = Installer(context)
    private val notification by lazy { UpdateNotification(context) }
    private val prefs by lazy { context.getSharedPreferences("updates", Context.MODE_PRIVATE) }

    // Android may delete it when it needs the room. Then it is fetched again.
    private val file = context.cacheDir.resolve("update.apk")

    @Volatile private var onScreen = false
    @Volatile private var gaveUp = false
    private var takingBack: Job? = null

    /** Reads a file. Call it once, when the phone has been unlocked. */
    fun start() {
        val sdk = Build.VERSION.SDK_INT.toUInt()
        val folder = context.noBackupFilesDir.path
        val updates = openUpdates(folder, BuildConfig.VERSION_NAME, sdk, BuildConfig.DEBUG, now())
        if (updates != null) {
            val wasUpdated = updates.wasUpdated()
            _view.value = UpdateView(updates.state(), installer.isAllowed(), wasUpdated = wasUpdated)
            if (wasUpdated) {
                file.delete()
                if (!onScreen) notification.wasUpdated()
            }
        }
        opened.complete(updates)
        if (updates == null) return
        scope.launch { plan(isStart = true) }
    }

    /** Our screens came or went. What came of a tap was for whoever tapped. */
    fun seen(yes: Boolean) {
        onScreen = yes
        if (yes) {
            notification.clear()
            val mayInstall = installer.isAllowed()
            val isNews = _view.value.let { it != null && it.mayInstall != mayInstall }
            _view.update { it?.copy(mayInstall = mayInstall) }
            scope.launch(Dispatchers.IO) {
                opened.await()?.saveAgain()
                if (isNews) plan()
            }
        } else {
            _view.update { it?.copy(doing = if (it.doing.isWork) it.doing else Doing.Nothing) }
        }
    }

    /**
     * Whether nothing lies over our screen. A question of Android does, so if there is none, the user has left it open
     * somewhere. If they said yes to it, we are gone before this.
     */
    fun inFront(yes: Boolean) {
        takingBack?.cancel()
        // What begins only now isn't left open. Android may take ten seconds to check it.
        if (!yes || _view.value?.doing != Doing.Installing) return
        takingBack = scope.launch(Dispatchers.IO) {
            delay(10_000)
            if (_view.value?.doing == Doing.Installing) installer.takeBackQuestion()
        }
    }

    // What the user can do.

    fun mayInstall() = installer.isAllowed()

    fun allow(yes: Boolean) = change {
        allow(yes)
        refresh(this)
        if (yes) this@Updater.look(asked = false)
    }

    fun setByItself(on: Boolean) = change { setByItself(on) }

    fun skip() = change { skip() }

    fun dismissNews() = _view.update { it?.copy(wasUpdated = false) }

    // Both show at once that they were heard, as something may have to end first.

    fun lookNow() {
        show(Doing.Looking)
        scope.launch { look(asked = true) }
    }

    fun installNow() {
        show(Doing.Fetching(0))
        scope.launch {
            alone { updates ->
                val offer = updates.state().offer ?: return@alone show(Doing.Nothing)
                try {
                    fetch(updates, offer)
                    installer.install(file, asked = true) {
                        if (engine.isBusy()) show(Doing.Waiting)
                        withTimeoutOrNull(LONGEST) { while (engine.isBusy()) delay(250) }
                        show(Doing.Installing)
                        true
                    }
                } catch (e: UpdateFailed) {
                    show(Doing.Failed(e.why))
                }
            }
        }
    }

    private fun change(what: suspend Updates.() -> Unit) {
        scope.launch(Dispatchers.IO) {
            val updates = opened.await() ?: return@launch
            updates.what()
            refresh(updates)
            plan()
        }
    }

    // What happens by itself, and what both have in common.

    suspend fun look(asked: Boolean) = alone { updates ->
        val there = updates.look(asked, now()) ?: return@alone
        val came = try {
            val answer = ByteArrayOutputStream()
            download(there, updateLimit().toLong(), answer)
            Doing.Looked(updates.answer(answer.toByteArray(), asked, now()))
        } catch (_: UpdateException.NotOurs) {
            Doing.NotLooked(Trouble.NOT_OURS)
        } catch (_: UpdateException.NoUse) {
            Doing.NotLooked(Trouble.SERVER)
        } catch (e: UpdateFailed) {
            if (e.why == Trouble.OFFLINE) updates.noAnswer(now())
            Doing.NotLooked(e.why)
        }
        gaveUp = false
        refresh(updates)
        if (asked) {
            // The user may have pressed "Update" meanwhile, for what was known before, or have gone.
            _view.update {
                if (it?.doing == Doing.Looking) it.copy(doing = if (onScreen) came else Doing.Nothing) else it
            }
            plan()
        }
    }

    /** Whether to try again a little later. */
    suspend fun fetchByItself(): Boolean {
        var again = false
        byItself { updates, offer ->
            try {
                fetch(updates, offer)
                gaveUp = false
            } catch (e: UpdateFailed) {
                if (!e.why.passes) throw e
                again = true
            }
        }
        return again
    }

    suspend fun installByItself() = byItself { updates, _ ->
        if (isGoodMoment() && updates.isOffered(file.path)) installer.install(file, asked = false, ::isGoodMoment)
    }

    /** Nobody types or reads on a dark screen. Only a clip may still be on its way, or the user has just said no. */
    private suspend fun isGoodMoment() = comesByItself() &&
        !context.getSystemService(PowerManager::class.java).isInteractive && !engine.isBusy()

    private fun comesByItself() = _view.value?.comesByItself == true

    private suspend fun byItself(what: suspend (Updates, UpdateOffer) -> Unit) = alone { updates ->
        val offer = updates.state().offer
        if (offer == null || !comesByItself()) return@alone
        try {
            what(updates, offer)
        } catch (_: UpdateFailed) {
            gaveUp = true
        }
    }

    /** Two at once would write the same file. */
    private suspend fun alone(what: suspend (Updates) -> Unit) = withContext(Dispatchers.IO) {
        val updates = opened.await() ?: return@withContext
        turn.withLock { what(updates) }
    }

    private suspend fun fetch(updates: Updates, offer: UpdateOffer) {
        if (updates.isOffered(file.path)) return
        val work = currentCoroutineContext()
        val size = offer.size.toLong()
        var isGood = false
        try {
            file.outputStream().use { into ->
                download(offer.url, size, into) {
                    work.ensureActive()
                    showProgress((it * 100 / size).toInt())
                }
            }
            isGood = updates.isOffered(file.path)
        } catch (_: IOException) {
            throw UpdateFailed(Trouble.DISK)
        } finally {
            // Part of one is of no use, and the phone may be full.
            if (!isGood) file.delete()
        }
        if (!isGood) throw UpdateFailed(Trouble.NOT_OURS)
    }

    /** Only to somebody who has asked for the update, also if it was being fetched already. */
    private fun showProgress(percent: Int) = _view.update {
        if (it?.doing is Doing.Fetching) it.copy(doing = Doing.Fetching(percent)) else it
    }

    /** What Android says. The new version hears that it has worked, and has noticed that by itself. */
    fun installed(status: Int, question: Intent?, asked: Boolean) {
        if (status == PackageInstaller.STATUS_SUCCESS) return
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION && asked && onScreen && question != null) {
            // An old question that was left open would only be shown again, and a yes to that does nothing.
            context.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
            return
        }
        val why = when (status) {
            // Nobody is there to answer, or they have said no.
            PackageInstaller.STATUS_PENDING_USER_ACTION, PackageInstaller.STATUS_FAILURE_ABORTED -> null
            PackageInstaller.STATUS_FAILURE_STORAGE -> Trouble.DISK
            PackageInstaller.STATUS_FAILURE_BLOCKED -> Trouble.NOT_ALLOWED
            else -> Trouble.BROKEN
        }
        show(if (asked && why != null) Doing.Failed(why) else Doing.Nothing)
        if (!asked) gaveUp = true
        scope.launch(Dispatchers.IO) {
            if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) installer.takeBackQuestion()
            plan()
        }
    }

    /** Has Android start us again for whatever comes next, and tells the user once about a new version. */
    suspend fun plan(isStart: Boolean = false) = withContext(Dispatchers.IO) {
        val updates = opened.await() ?: return@withContext
        val view = _view.value ?: return@withContext
        val plan = Plan.of(view, isHere = updates.isOffered(file.path), gaveUp)
        UpdateJobs.plan(context, updates.nextLook(now())?.let { (it - now()).toLong() }, plan, isStart)
        val version = view.state.offer?.version
        if (plan.tell && version != null && !onScreen && prefs.getString(TOLD, null) != version) {
            if (notification.offers(version)) prefs.edit { putString(TOLD, version) }
        }
    }

    private fun show(doing: Doing) = _view.update { it?.copy(doing = doing) }

    private fun refresh(updates: Updates) = _view.update { it?.copy(state = updates.state()) }

    private fun now() = System.currentTimeMillis().toULong()

    private companion object {
        const val TOLD = "told"

        /** No clip takes so long. A device that keeps announcing new ones could otherwise put off every update. */
        val LONGEST = 10.minutes
    }
}

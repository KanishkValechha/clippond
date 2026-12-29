package app.clippond.update

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageInstaller.SessionParams
import android.provider.Settings
import androidx.core.net.toUri
import app.clippond.app
import java.io.File
import java.io.IOException

/**
 * Hands a new version to Android. That checks once more that it is signed with our key, ends this process and puts it
 * in place, or leaves everything as it was.
 */
class Installer(private val context: Context) {
    private val packages = context.packageManager

    fun isAllowed() = packages.canRequestPackageInstalls()

    /**
     * `file` has been checked. What becomes of it goes to [InstallResult]. Copying takes a while, so `isGoodMoment`
     * has the last word.
     */
    suspend fun install(file: File, asked: Boolean, isGoodMoment: suspend () -> Boolean) {
        if (!isNewer(file)) throw UpdateFailed(Trouble.BROKEN)
        giveUp { true }
        try {
            val installer = packages.packageInstaller
            val params = SessionParams(SessionParams.MODE_FULL_INSTALL)
            params.setAppPackageName(context.packageName)
            params.setSize(file.length())
            // The user has said yes to us. Android may still want to ask.
            params.setRequireUserAction(SessionParams.USER_ACTION_NOT_REQUIRED)
            installer.openSession(installer.createSession(params)).use { session ->
                session.openWrite("Clippond", 0, file.length()).use { into ->
                    file.inputStream().use { it.copyTo(into) }
                    session.fsync(into)
                }
                if (isGoodMoment()) session.commit(InstallResult.wanted(context, asked)) else session.abandon()
            }
        } catch (_: IOException) {
            giveUp { true }
            throw UpdateFailed(Trouble.DISK)
        } catch (_: SecurityException) {
            // Nobody may install anything on this phone, or Android has ended the session.
            throw UpdateFailed(Trouble.NOT_ALLOWED)
        }
    }

    /** A new version that still waits for its moment isn't touched. Android has nothing to ask about it yet. */
    fun takeBackQuestion() = giveUp { it.isCommitted }

    private fun giveUp(which: (PackageInstaller.SessionInfo) -> Boolean) {
        val installer = packages.packageInstaller
        installer.mySessions.filter(which).forEach {
            try {
                installer.abandonSession(it.sessionId)
            } catch (_: SecurityException) {
                // It has just ended by itself.
            }
        }
    }

    private fun isNewer(file: File): Boolean {
        val new = packages.getPackageArchiveInfo(file.path, 0) ?: return false
        val old = packages.getPackageInfo(context.packageName, 0)
        return new.packageName == old.packageName && new.longVersionCode > old.longVersionCode
    }

    companion object {
        /** Where the user allows it. */
        fun question(context: Context) =
            Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, "package:${context.packageName}".toUri())
    }
}

/** Android says what became of an installation, unless it has ended us for it. */
class InstallResult : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        context.app.updater.installed(
            intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE),
            intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java),
            intent.getBooleanExtra(ASKED, false),
        )
    }

    companion object {
        private const val ASKED = "asked"

        fun wanted(context: Context, asked: Boolean) = PendingIntent.getBroadcast(
            context,
            0,
            Intent(context, InstallResult::class.java).putExtra(ASKED, asked),
            // Android adds its answer.
            PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        ).intentSender
    }
}

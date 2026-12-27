package app.clippond.keyboard.clips

import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.os.UserManager
import app.clippond.sync.broadcasts
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onStart

/**
 * Whether private storage is open, which it is from the first unlock after a restart
 * on. The keyboard is needed before that, to type the password.
 */
internal fun Context.isUnlocked() = getSystemService(UserManager::class.java).isUserUnlocked

internal fun Context.unlocked(): Flow<Boolean> =
    broadcasts(Intent.ACTION_USER_UNLOCKED, Intent.ACTION_USER_PRESENT)
        .map { isUnlocked() }
        .onStart { emit(isUnlocked()) }
        .distinctUntilChanged()

/** Whether clips may be on the screen. The keyboard also works on the lock screen, for whoever holds the phone. */
internal fun Context.mayShowClips(): Flow<Boolean> {
    val lock = getSystemService(KeyguardManager::class.java)
    return broadcasts(Intent.ACTION_USER_UNLOCKED, Intent.ACTION_USER_PRESENT, Intent.ACTION_SCREEN_ON)
        .map {}
        .onStart { emit(Unit) }
        .map { isUnlocked() && !lock.isDeviceLocked }
        .distinctUntilChanged()
}

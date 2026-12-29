package app.clippond.update

import android.app.NotificationManager
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class UpdateNotificationTest {
    private val context = RuntimeEnvironment.getApplication()
    private val android = shadowOf(context.getSystemService(NotificationManager::class.java))
    private val notification = UpdateNotification(context)

    @Test
    fun `knows whether the user could see it`() {
        android.setNotificationsEnabled(false)
        assertEquals(false, notification.offers("0.1.3"))
        assertEquals(0, android.size())
        android.setNotificationsEnabled(true)
        assertEquals(true, notification.offers("0.1.3"))
        assertEquals(1, android.size())
    }
}

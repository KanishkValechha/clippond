package app.clippond.update

import android.content.pm.PackageInfo
import java.io.File
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class InstallerTest {
    private val context = RuntimeEnvironment.getApplication()
    private val packages = context.packageManager
    private val installer = Installer(context)

    private fun apk(versionCode: Long): File {
        val file = context.cacheDir.resolve("update.apk").apply { writeText("made up") }
        val info = PackageInfo().apply {
            packageName = context.packageName
            longVersionCode = versionCode
        }
        shadowOf(packages).setPackageArchiveInfo(file.path, info)
        return file
    }

    @Test
    fun `asks for a good moment once more when all is copied`() = runTest {
        val file = apk(1000)
        var copied = 0
        installer.install(file, asked = false) {
            copied = packages.packageInstaller.mySessions.size
            false
        }
        assertEquals("it asked before there was anything to install", 1, copied)
        assertEquals("the installation is still there", 0, packages.packageInstaller.mySessions.size)
        installer.install(file, asked = false) { true }
        assertEquals(1, packages.packageInstaller.mySessions.size)
    }

    @Test
    fun `an older version is not even tried`() {
        val file = apk(0)
        val failed = assertThrows(UpdateFailed::class.java) {
            runTest { installer.install(file, asked = true) { true } }
        }
        assertEquals(Trouble.BROKEN, failed.why)
        assertEquals(0, packages.packageInstaller.mySessions.size)
    }
}

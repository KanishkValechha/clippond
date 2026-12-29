package app.clippond.update

import android.app.job.JobScheduler
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class UpdateJobsTest {
    private val context = RuntimeEnvironment.getApplication()
    private val android = context.getSystemService(JobScheduler::class.java)
    private val nothing = Plan(fetch = false, install = false, tell = false)

    private fun plan(lookInMs: Long?, plan: Plan = nothing, isStart: Boolean = false) =
        UpdateJobs.plan(context, lookInMs, plan, isStart)

    private fun planned() = android.allPendingJobs.associate { it.id to it.minLatencyMillis }

    @Test
    fun `a start leaves alone what it may have been started for`() {
        plan(lookInMs = 1000)
        assertEquals(mapOf(1 to 1000L), planned())
        plan(lookInMs = 2000, isStart = true)
        assertEquals(mapOf(1 to 1000L), planned())
        plan(lookInMs = 2000)
        assertEquals(mapOf(1 to 2000L), planned())
    }

    @Test
    fun `a start plans what is missing and takes away what nobody wants`() {
        plan(lookInMs = null, nothing.copy(fetch = true))
        assertEquals(setOf(2), planned().keys)
        plan(lookInMs = 1000, nothing.copy(install = true), isStart = true)
        assertEquals(setOf(1, 3), planned().keys)
        plan(lookInMs = null)
        assertEquals(emptyMap<Int, Long>(), planned())
    }
}

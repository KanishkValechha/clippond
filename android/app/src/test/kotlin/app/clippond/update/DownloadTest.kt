package app.clippond.update

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class DownloadTest {
    /** Answers one request with this, and hangs up. */
    private fun server(answer: String): String {
        val socket = ServerSocket(0, 1, InetAddress.getLoopbackAddress())
        thread {
            socket.use {
                it.accept().use { client ->
                    val request = client.getInputStream().bufferedReader()
                    while (!request.readLine().isNullOrEmpty()) Unit
                    client.getOutputStream().write(answer.toByteArray())
                }
            }
        }
        return "http://127.0.0.1:${socket.localPort}/file"
    }

    private fun answer(body: String, length: Int = body.length, status: String = "200 OK") =
        "HTTP/1.1 $status\r\nContent-Length: $length\r\nConnection: close\r\n\r\n$body"

    private fun trouble(url: String, limit: Long = 100, into: OutputStream = ByteArrayOutputStream()) =
        assertThrows(UpdateFailed::class.java) { download(url, limit, into) }.why

    @Test
    fun `gets the whole file`() {
        val into = ByteArrayOutputStream()
        var last = 0L
        download(server(answer("new")), 3, into) { last = it }
        assertEquals("new", into.toString())
        assertEquals(3L, last)
    }

    @Test
    fun `says what went wrong`() {
        assertEquals(Trouble.SERVER, trouble(server(answer("", status = "404 Not Found"))))
        assertEquals("too long", Trouble.SERVER, trouble(server(answer("four")), limit = 3))
        assertEquals("no answer", Trouble.SERVER, trouble(server("")))
        assertEquals(Trouble.CUT_OFF, trouble(server(answer("ne", length = 3))))
        val nobody = ServerSocket(0).use { it.localPort }
        assertEquals(Trouble.OFFLINE, trouble("http://127.0.0.1:$nobody/"))
        val elsewhere = answer("", status = "302 Found\r\nLocation: http://127.0.0.1:$nobody/")
        assertEquals("somebody was asked", Trouble.SERVER, trouble(server(elsewhere)))
        val full = object : OutputStream() {
            override fun write(b: Int) = throw IOException("full")
        }
        assertEquals(Trouble.DISK, trouble(server(answer("new")), into = full))
    }
}

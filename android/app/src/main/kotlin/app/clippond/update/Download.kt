package app.clippond.update

import java.io.IOException
import java.io.OutputStream
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.URL
import java.net.UnknownHostException

/**
 * Writes what is at this address, and no more than `limit` bytes of it. Android refuses addresses without TLS. It
 * blocks, and `soFar` hears now and then how much there is.
 */
fun download(url: String, limit: Long, into: OutputStream, soFar: (Long) -> Unit = {}) {
    val connection = URL(url).openConnection() as HttpURLConnection
    connection.connectTimeout = 15_000
    connection.readTimeout = 30_000
    // Android would name the model of the phone here.
    connection.setRequestProperty("User-Agent", "Clippond")
    // Android would keep it for the next time, and then not notice in [connect] that the network is gone.
    connection.setRequestProperty("Connection", "close")
    try {
        connect(connection)
        if (answer(connection) != HttpURLConnection.HTTP_OK) throw UpdateFailed(Trouble.SERVER)
        val from = connection.inputStream
        val piece = ByteArray(64 * 1024)
        var sum = 0L
        while (true) {
            val n = from.read(piece)
            if (n < 0) break
            sum += n
            if (sum > limit) throw UpdateFailed(Trouble.SERVER)
            write(into, piece, n)
            soFar(sum)
        }
    } catch (_: IOException) {
        // It answered at first, and then no longer.
        throw UpdateFailed(Trouble.CUT_OFF)
    } finally {
        connection.disconnect()
    }
}

/** Only here we know that nobody was asked. GitHub leads on to other servers, and those are reached in [answer]. */
private fun connect(connection: HttpURLConnection) {
    try {
        connection.connect()
    } catch (e: IOException) {
        val offline = e is UnknownHostException || e is ConnectException ||
            e is NoRouteToHostException || e is SocketTimeoutException
        throw UpdateFailed(if (offline) Trouble.OFFLINE else Trouble.SERVER)
    }
}

private fun answer(connection: HttpURLConnection) = try {
    connection.responseCode
} catch (_: IOException) {
    throw UpdateFailed(Trouble.SERVER)
}

private fun write(into: OutputStream, piece: ByteArray, n: Int) {
    try {
        into.write(piece, 0, n)
    } catch (_: IOException) {
        throw UpdateFailed(Trouble.DISK)
    }
}

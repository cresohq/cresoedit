package dev.creso.edit

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.Socket
import java.net.SocketAddress
import java.net.SocketException
import java.net.SocketTimeoutException
import javax.net.SocketFactory

/** Sockets that all lead to one computer of Smart Connect, whatever address they are told. No port is opened for it. */
internal class SmartSockets(private val computer: Long) : SocketFactory() {
    override fun createSocket(): Socket = SmartSocket(computer)

    override fun createSocket(host: String?, port: Int): Socket = connected()

    override fun createSocket(host: String?, port: Int, localHost: InetAddress?, localPort: Int): Socket = connected()

    override fun createSocket(host: InetAddress?, port: Int): Socket = connected()

    override fun createSocket(address: InetAddress?, port: Int, localAddress: InetAddress?, localPort: Int): Socket = connected()

    private fun connected() = SmartSocket(computer).also { it.connect(null, 0) }
}

private class SmartSocket(private val computer: Long) : Socket() {
    /** `null` before [connect] and after [close]. */
    private var stream: Long? = null
    private var connected = false
    private var closed = false

    @Volatile
    private var readTimeoutMs = 0

    override fun connect(endpoint: SocketAddress?) = connect(endpoint, 0)

    /** Takes as long as the native code gives it: a way through a relay needs more than one in the local network. */
    override fun connect(endpoint: SocketAddress?, timeout: Int) {
        val stream = synchronized(this) {
            if (closed) throw SocketException("closed")
            NativeSmart.stream(computer).also { stream = it }
        }
        NativeSmart.connect(stream)
        synchronized(this) { connected = true }
    }

    private fun open(): Long = synchronized(this) { stream } ?: throw SocketException("closed")

    private val input = object : InputStream() {
        override fun read(): Int {
            val one = ByteArray(1)
            return if (read(one, 0, 1) < 0) -1 else one[0].toInt() and 0xff
        }

        override fun read(into: ByteArray, offset: Int, length: Int): Int {
            if (length == 0) return 0
            return when (val count = NativeSmart.read(open(), into, offset, length, readTimeoutMs)) {
                NativeSmart.TIMED_OUT -> throw SocketTimeoutException()
                else -> count
            }
        }

        override fun close() = this@SmartSocket.close()
    }

    private val output = object : OutputStream() {
        override fun write(byte: Int) = write(byteArrayOf(byte.toByte()), 0, 1)

        override fun write(from: ByteArray, offset: Int, length: Int) = NativeSmart.write(open(), from, offset, length)

        override fun close() = this@SmartSocket.close()
    }

    override fun getInputStream(): InputStream = input

    override fun getOutputStream(): OutputStream = output

    override fun close() {
        val ended = synchronized(this) {
            closed = true
            stream.also { stream = null }
        }
        if (ended != null) NativeSmart.end(ended)
    }

    override fun isConnected(): Boolean = synchronized(this) { connected }

    override fun isClosed(): Boolean = synchronized(this) { closed }

    override fun setSoTimeout(timeout: Int) {
        readTimeoutMs = timeout
    }

    override fun getSoTimeout(): Int = readTimeoutMs

    // There is nothing below it that these could change.
    override fun setTcpNoDelay(on: Boolean) = Unit

    override fun shutdownInput() = throw IOException("only close works")

    override fun shutdownOutput() = throw IOException("only close works")

    override fun isInputShutdown(): Boolean = false

    override fun isOutputShutdown(): Boolean = false
}

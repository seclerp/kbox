package dev.kbox.daemon.server

import dev.kbox.daemon.grpc.DaemonServiceImpl
import io.grpc.Server
import io.grpc.ServerBuilder
import java.util.concurrent.TimeUnit

class DaemonServer(
    val port: Int,
    val service: DaemonServiceImpl = DaemonServiceImpl(),
    serverBuilder: ServerBuilder<*>? = null
) {
    private val server: Server = (serverBuilder ?: ServerBuilder.forPort(port))
        .addService(service)
        .build()

    val boundPort: Int
        get() = server.port

    fun start(): DaemonServer {
        server.start()
        service.logInfo("Daemon server started, listening on port $boundPort")
        Runtime.getRuntime().addShutdownHook(
            Thread {
                this@DaemonServer.stop()
            }
        )
        return this
    }

    fun stop() {
        service.logInfo("Daemon server shutting down...")
        server.shutdown()
        try {
            if (!server.awaitTermination(5, TimeUnit.SECONDS)) {
                server.shutdownNow()
            }
        } catch (_: InterruptedException) {
            server.shutdownNow()
        }
    }

    fun awaitTermination() {
        server.awaitTermination()
    }
}

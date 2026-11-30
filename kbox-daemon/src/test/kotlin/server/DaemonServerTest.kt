package dev.kbox.daemon.server

import dev.kbox.daemon.grpc.DaemonServiceImpl
import dev.kbox.daemon.proto.DaemonServiceGrpcKt
import dev.kbox.daemon.proto.compileRequest
import io.grpc.ManagedChannelBuilder
import io.grpc.StatusException
import kotlinx.coroutines.runBlocking
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

class DaemonServerTest {

    @Test
    fun testDaemonServerLifecycle() = runBlocking {
        val service = DaemonServiceImpl()
        val server = DaemonServer(0, service)
        server.start()

        val port = server.boundPort
        assertTrue(port > 0, "Server should be bound to an ephemeral port")

        val channel = ManagedChannelBuilder.forAddress("localhost", port)
            .usePlaintext()
            .build()

        try {
            val stub = DaemonServiceGrpcKt.DaemonServiceCoroutineStub(channel)
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {})
            }
            assertEquals(io.grpc.Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertEquals("compiler_target must be specified", ex.status.description)
        } finally {
            channel.shutdownNow()
            channel.awaitTermination(5, TimeUnit.SECONDS)
            server.stop()
        }
    }
}

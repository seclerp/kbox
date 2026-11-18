package dev.kbox.daemon.grpc

import dev.kbox.daemon.test.PingRequest
import dev.kbox.daemon.test.PingResponse
import dev.kbox.daemon.test.TestServiceGrpcKt
import dev.kbox.daemon.test.pingRequest
import dev.kbox.daemon.test.pingResponse
import io.grpc.inprocess.InProcessChannelBuilder
import io.grpc.inprocess.InProcessServerBuilder
import kotlinx.coroutines.runBlocking
import kotlin.test.Test
import kotlin.test.assertEquals

class GrpcKotlinTest {

    private class TestServiceImpl : TestServiceGrpcKt.TestServiceCoroutineImplBase() {
        override suspend fun ping(request: PingRequest): PingResponse {
            return pingResponse {
                reply = "pong: ${request.message}"
            }
        }
    }

    @Test
    fun testServiceImplementation() = runBlocking {
        val service = TestServiceImpl()
        val request = pingRequest {
            message = "hello"
        }
        val response = service.ping(request)
        assertEquals("pong: hello", response.reply)
    }

    @Test
    fun testInProcessClientServer() = runBlocking {
        val serverName = InProcessServerBuilder.generateName()
        val server = InProcessServerBuilder
            .forName(serverName)
            .directExecutor()
            .addService(TestServiceImpl())
            .build()
            .start()

        val channel = InProcessChannelBuilder
            .forName(serverName)
            .directExecutor()
            .build()

        try {
            val stub = TestServiceGrpcKt.TestServiceCoroutineStub(channel)
            val response = stub.ping(pingRequest { message = "world" })
            assertEquals("pong: world", response.reply)
        } finally {
            channel.shutdownNow()
            server.shutdownNow()
        }
    }
}

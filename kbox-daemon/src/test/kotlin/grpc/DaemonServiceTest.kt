package dev.kbox.daemon.grpc

import dev.kbox.daemon.proto.Compiler
import dev.kbox.daemon.proto.DaemonServiceGrpcKt
import dev.kbox.daemon.proto.LogLevel
import dev.kbox.daemon.proto.LogMessage
import dev.kbox.daemon.proto.compileRequest
import dev.kbox.daemon.proto.logsRequest
import io.grpc.Status
import io.grpc.StatusException
import io.grpc.inprocess.InProcessChannelBuilder
import io.grpc.inprocess.InProcessServerBuilder
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import java.io.File
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

class DaemonServiceTest {

    private lateinit var serverName: String
    private lateinit var service: DaemonServiceImpl
    private lateinit var server: io.grpc.Server
    private lateinit var channel: io.grpc.ManagedChannel
    private lateinit var stub: DaemonServiceGrpcKt.DaemonServiceCoroutineStub

    @BeforeTest
    fun setUp() {
        serverName = InProcessServerBuilder.generateName()
        service = DaemonServiceImpl()
        server = InProcessServerBuilder
            .forName(serverName)
            .directExecutor()
            .addService(service)
            .build()
            .start()

        channel = InProcessChannelBuilder
            .forName(serverName)
            .directExecutor()
            .build()

        stub = DaemonServiceGrpcKt.DaemonServiceCoroutineStub(channel)
    }

    @AfterTest
    fun tearDown() {
        channel.shutdownNow()
        server.shutdownNow()
    }

    @Test
    fun testCompileReleaseVersionUnimplemented() = runBlocking {
        val ex = assertFailsWith<StatusException> {
            stub.compile(compileRequest {
                fromRelease = "2.1.0"
                compiler = Compiler.KT_TO_JS_KLIB
                inputs.add("/tmp/test.kt")
                outputDir = "/tmp/out"
            })
        }
        assertEquals(Status.Code.UNIMPLEMENTED, ex.status.code)
        assertTrue(ex.status.description?.contains("from_release") == true)
    }

    @Test
    fun testCompileUnsetCompilerOption() = runBlocking {
        val ex = assertFailsWith<StatusException> {
            stub.compile(compileRequest {
                compiler = Compiler.KT_TO_JS_KLIB
                inputs.add("/tmp/test.kt")
                outputDir = "/tmp/out"
            })
        }
        assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
        assertTrue(ex.status.description?.contains("from_sources must be specified") == true)
    }

    @Test
    fun testCompileBlankSourcesFolder() = runBlocking {
        val ex = assertFailsWith<StatusException> {
            stub.compile(compileRequest {
                fromSources = "   "
                compiler = Compiler.KT_TO_JS_KLIB
                inputs.add("/tmp/test.kt")
                outputDir = "/tmp/out"
            })
        }
        assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
        assertTrue(ex.status.description?.contains("from_sources must not be blank") == true)
    }

    @Test
    fun testCompileNonExistentSourcesFolder() = runBlocking {
        val ex = assertFailsWith<StatusException> {
            stub.compile(compileRequest {
                fromSources = "/non/existent/path/to/kotlin/sources"
                compiler = Compiler.KT_TO_JS_KLIB
                inputs.add("/tmp/test.kt")
                outputDir = "/tmp/out"
            })
        }
        assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
        assertTrue(ex.status.description?.contains("from_sources does not exist") == true)
    }

    @Test
    fun testCompileUnspecifiedStage() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-unspecified-stage").toFile()
        try {
            val testFile = File(tempDir, "test.kt").apply { writeText("fun test() {}") }
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    fromSources = tempDir.absolutePath
                    compiler = Compiler.COMPILER_UNSPECIFIED
                    inputs.add(testFile.absolutePath)
                    outputDir = File(tempDir, "out").absolutePath
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertTrue(ex.status.description?.contains("compiler stage must be specified") == true)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileEmptyInputs() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-empty-inputs").toFile()
        try {
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    fromSources = tempDir.absolutePath
                    compiler = Compiler.KT_TO_JS_KLIB
                    outputDir = File(tempDir, "out").absolutePath
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertTrue(ex.status.description?.contains("inputs must not be empty") == true)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileBlankOutputDir() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-blank-output").toFile()
        try {
            val testFile = File(tempDir, "test.kt").apply { writeText("fun test() {}") }
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    fromSources = tempDir.absolutePath
                    compiler = Compiler.KT_TO_JS_KLIB
                    inputs.add(testFile.absolutePath)
                    outputDir = "   "
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertTrue(ex.status.description?.contains("output_dir must not be blank") == true)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileMissingInputFile() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-missing-input").toFile()
        try {
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    fromSources = tempDir.absolutePath
                    compiler = Compiler.KT_TO_JS_KLIB
                    inputs.add(File(tempDir, "non_existent.kt").absolutePath)
                    outputDir = File(tempDir, "out").absolutePath
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertTrue(ex.status.description?.contains("Input file does not exist") == true)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileKlibToJsMultipleInputs() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-multiple-klib-inputs").toFile()
        try {
            val klib1 = File(tempDir, "lib1.klib").apply { createNewFile() }
            val klib2 = File(tempDir, "lib2.klib").apply { createNewFile() }
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    fromSources = tempDir.absolutePath
                    compiler = Compiler.KLIB_TO_JS
                    inputs.addAll(listOf(klib1.absolutePath, klib2.absolutePath))
                    outputDir = File(tempDir, "out").absolutePath
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertTrue(ex.status.description?.contains("KLIB_TO_JS requires exactly one input") == true)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testSubscribeLogs() = runBlocking {
        val collectedLogs = mutableListOf<LogMessage>()

        val collectJob = launch {
            stub.subscribeLogs(logsRequest {}).take(2).toList(collectedLogs)
        }

        // Give the collector a moment to subscribe, then emit logs
        service.logInfo("First test log")
        service.logWarn("Second test log")

        withTimeout(5000) {
            collectJob.join()
        }

        assertEquals(2, collectedLogs.size)
        assertEquals(LogLevel.LOG_LEVEL_INFO, collectedLogs[0].level)
        assertEquals("First test log", collectedLogs[0].message)
        assertEquals(LogLevel.LOG_LEVEL_WARN, collectedLogs[1].level)
        assertEquals("Second test log", collectedLogs[1].message)
    }

    @Test
    fun testCompileSuccessWithValidSources() = runBlocking {
        val monorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")
        if (!monorepoDir.exists()) return@runBlocking

        val tempDir = kotlin.io.path.createTempDirectory("kbox-grpc-test-success").toFile()
        try {
            val testFile = File(tempDir, "test.kt")
            testFile.writeText("fun hello(): String = \"world\"")

            val outDir = File(tempDir, "out")

            val response = stub.compile(compileRequest {
                fromSources = monorepoDir.absolutePath
                compiler = Compiler.KT_TO_JS_KLIB
                inputs.add(testFile.absolutePath)
                outputDir = outDir.absolutePath
                args.addAll(listOf("-ir-output-name", "test"))
            })

            assertEquals("OK", response.exitCode)
            assertEquals(0, response.exitCodeValue)
            assertTrue(response.timeMs >= 0)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileErrorsWithValidSources() = runBlocking {
        val monorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")
        if (!monorepoDir.exists()) return@runBlocking

        val tempDir = kotlin.io.path.createTempDirectory("kbox-grpc-test-errors").toFile()
        try {
            val testFile = File(tempDir, "test.kt")
            testFile.writeText("val x: Int = \"invalid type\"")

            val outDir = File(tempDir, "out")

            val response = stub.compile(compileRequest {
                fromSources = monorepoDir.absolutePath
                compiler = Compiler.KT_TO_JS_KLIB
                inputs.add(testFile.absolutePath)
                outputDir = outDir.absolutePath
                args.addAll(listOf("-ir-output-name", "test"))
            })

            assertEquals("COMPILATION_ERROR", response.exitCode)
            assertEquals(1, response.exitCodeValue)
            assertTrue(response.diagnosticsList.isNotEmpty())

            val errorDiag = response.diagnosticsList.find { it.severity == dev.kbox.daemon.proto.DiagnosticSeverity.DIAGNOSTIC_SEVERITY_ERROR }
            assertNotNull(errorDiag)
            assertTrue(errorDiag.message.contains("Initializer type mismatch") || errorDiag.message.contains("type mismatch"))
            assertTrue(errorDiag.hasLocation())
            assertEquals(testFile.absolutePath, errorDiag.location.path)
            assertEquals(1, errorDiag.location.line)
            assertEquals(12, errorDiag.location.column)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testConcurrentCompilations() = runBlocking {
        val monorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")
        if (!monorepoDir.exists()) return@runBlocking

        val tempDir = kotlin.io.path.createTempDirectory("kbox-grpc-concurrent").toFile()
        try {
            val jobs = (1..3).map { i ->
                async {
                    val testFile = File(tempDir, "test$i.kt")
                    testFile.writeText("fun test$i(): Int = $i")

                    val outDir = File(tempDir, "out$i")

                    stub.compile(compileRequest {
                        fromSources = monorepoDir.absolutePath
                        compiler = Compiler.KT_TO_JS_KLIB
                        inputs.add(testFile.absolutePath)
                        outputDir = outDir.absolutePath
                        args.addAll(listOf("-ir-output-name", "test$i"))
                    })
                }
            }

            val responses = jobs.awaitAll()
            assertEquals(3, responses.size)
            for (res in responses) {
                assertEquals("OK", res.exitCode)
                assertEquals(0, res.exitCodeValue)
            }
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileTwoStagesPipeline() = runBlocking {
        val monorepoDir = File("/Users/seclerp/Work/kotlin/kotlin-swc-box-tests")
        if (!monorepoDir.exists()) return@runBlocking

        val tempDir = kotlin.io.path.createTempDirectory("kbox-grpc-two-stages").toFile()
        try {
            val sourceFile = File(tempDir, "main.kt")
            sourceFile.writeText("fun main() { println(\"hello\") }")

            val klibDir = File(tempDir, "build/klib")
            val jsDir = File(tempDir, "build/js")

            // Stage 1: KT_TO_JS_KLIB
            val stage1Response = stub.compile(compileRequest {
                fromSources = monorepoDir.absolutePath
                compiler = Compiler.KT_TO_JS_KLIB
                inputs.add(sourceFile.absolutePath)
                outputDir = klibDir.absolutePath
                args.addAll(listOf("-ir-output-name", "main"))
            })

            assertEquals("OK", stage1Response.exitCode)
            assertEquals(0, stage1Response.exitCodeValue)
            assertTrue(klibDir.exists())

            // Stage 2: KLIB_TO_JS
            val stage2Response = stub.compile(compileRequest {
                fromSources = monorepoDir.absolutePath
                compiler = Compiler.KLIB_TO_JS
                inputs.add(klibDir.absolutePath)
                outputDir = jsDir.absolutePath
                args.addAll(listOf("-ir-output-name", "main"))
            })

            assertEquals("OK", stage2Response.exitCode)
            assertEquals(0, stage2Response.exitCodeValue)
            assertTrue(jsDir.exists())
            val jsFiles = jsDir.walkTopDown().filter { it.extension == "js" || it.extension == "mjs" }.toList()
            assertTrue(jsFiles.isNotEmpty(), "Expected generated JS file in $jsDir")
        } finally {
            tempDir.deleteRecursively()
        }
    }
}

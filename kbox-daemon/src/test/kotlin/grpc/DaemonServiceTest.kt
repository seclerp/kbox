package dev.kbox.daemon.grpc

import dev.kbox.daemon.assumeLocalKotlinDist
import dev.kbox.daemon.fakeCompilerJar
import dev.kbox.daemon.proto.CompilerArgCategory
import dev.kbox.daemon.proto.CompilerArgValueType
import dev.kbox.daemon.proto.CompilerTarget
import dev.kbox.daemon.proto.DaemonServiceGrpcKt
import dev.kbox.daemon.proto.DiagnosticSeverity
import dev.kbox.daemon.proto.LogLevel
import dev.kbox.daemon.proto.LogMessage
import dev.kbox.daemon.proto.compileRequest
import dev.kbox.daemon.proto.compilerArgsRequest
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
import kotlin.test.assertFalse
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
    fun testCompileUnspecifiedCompilerTarget() = runBlocking {
        val ex = assertFailsWith<StatusException> {
            stub.compile(compileRequest {
                compilerTarget = CompilerTarget.COMPILER_TARGET_UNSPECIFIED
                outputDir = "/tmp/out"
            })
        }
        assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
        assertEquals("compiler_target must be specified", ex.status.description)
    }

    @Test
    fun testCompileEmptyCompilerJarFiles() = runBlocking {
        val ex = assertFailsWith<StatusException> {
            stub.compile(compileRequest {
                compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                args.add("-version")
                outputDir = "/tmp/out"
            })
        }
        assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
        assertEquals("compiler_jar_files must not be empty", ex.status.description)
    }

    @Test
    fun testCompileMissingCompilerJarFile() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-missing-jar").toFile()
        try {
            val missingJar = File(tempDir, "missing-compiler.jar")
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                    compilerJarFiles.add(missingJar.absolutePath)
                    args.add("-version")
                    outputDir = File(tempDir, "out").absolutePath
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertTrue(
                ex.status.description?.contains("Compiler JAR file does not exist:") == true,
                "Unexpected description: ${ex.status.description}"
            )
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileEmptyArgs() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-empty-args").toFile()
        try {
            val dummyJar = File(tempDir, "compiler.jar").apply { createNewFile() }
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                    compilerJarFiles.add(dummyJar.absolutePath)
                    outputDir = File(tempDir, "out").absolutePath
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertEquals("args must not be empty", ex.status.description)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileBlankOutputDir() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-blank-output").toFile()
        try {
            val dummyJar = File(tempDir, "compiler.jar").apply { createNewFile() }
            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                    compilerJarFiles.add(dummyJar.absolutePath)
                    args.add("-version")
                    outputDir = "   "
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertEquals("output_dir must not be blank", ex.status.description)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testCompileRelativeJarPathResolvedAgainstCwd() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-relative-jar").toFile()
        try {
            val libsDir = File(tempDir, "libs").apply { mkdirs() }
            File(libsDir, "dummy compiler.jar").createNewFile()

            val ex = assertFailsWith<StatusException> {
                stub.compile(compileRequest {
                    compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                    cwd = tempDir.absolutePath
                    compilerJarFiles.add("libs/dummy compiler.jar")
                    outputDir = "out"
                })
            }
            // Relative JAR path resolved against cwd and passed existence + URL conversion;
            // validation then proceeds to reject empty args.
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertEquals("args must not be empty", ex.status.description)
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testFetchCompilerArgsUnspecifiedTarget() = runBlocking {
        val ex = assertFailsWith<StatusException> {
            stub.fetchCompilerArgs(compilerArgsRequest {
                target = CompilerTarget.COMPILER_TARGET_UNSPECIFIED
                compilerJarFiles.add("/tmp/compiler.jar")
            })
        }
        assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
        assertEquals("target must be specified", ex.status.description)
    }

    @Test
    fun testFetchCompilerArgsEmptyCompilerJarFiles() = runBlocking {
        val ex = assertFailsWith<StatusException> {
            stub.fetchCompilerArgs(compilerArgsRequest {
                target = CompilerTarget.COMPILER_TARGET_JS
            })
        }
        assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
        assertEquals("compiler_jar_files must not be empty", ex.status.description)
    }

    @Test
    fun testFetchCompilerArgsMissingCompilerJarFile() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-args-missing-jar").toFile()
        try {
            val missingJar = File(tempDir, "missing-compiler.jar")
            val ex = assertFailsWith<StatusException> {
                stub.fetchCompilerArgs(compilerArgsRequest {
                    target = CompilerTarget.COMPILER_TARGET_JS
                    compilerJarFiles.add(missingJar.absolutePath)
                })
            }
            assertEquals(Status.Code.INVALID_ARGUMENT, ex.status.code)
            assertTrue(
                ex.status.description?.startsWith("Compiler JAR file does not exist:") == true,
                "Unexpected description: ${ex.status.description}"
            )
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testFetchCompilerArgsRelativeEmptyJarFailsInternally() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-args-empty-jar").toFile()
        try {
            val libsDir = File(tempDir, "libs").apply { mkdirs() }
            File(libsDir, "dummy compiler.jar").createNewFile()

            val ex = assertFailsWith<StatusException> {
                stub.fetchCompilerArgs(compilerArgsRequest {
                    target = CompilerTarget.COMPILER_TARGET_JS
                    cwd = tempDir.absolutePath
                    compilerJarFiles.add("libs/dummy compiler.jar")
                })
            }
            // Relative JAR path resolved against cwd and passed validation;
            // the empty JAR has no compiler arguments classes.
            assertEquals(Status.Code.INTERNAL, ex.status.code)
            assertTrue(
                ex.status.description?.startsWith("Failed to fetch compiler arguments") == true,
                "Unexpected description: ${ex.status.description}"
            )
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun testFetchCompilerArgsFromFakeCompiler() = runBlocking {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-args-fake-compiler")
        try {
            val jars = fakeCompilerJar(tempDir)
            val response = stub.fetchCompilerArgs(compilerArgsRequest {
                target = CompilerTarget.COMPILER_TARGET_JS
                compilerJarFiles.addAll(jars.map { it.toAbsolutePath().toString() })
            })

            val flags = response.argsList.map { it.flag }
            assertEquals(flags.sorted(), flags)
            assertEquals(flags.distinct(), flags)
            val byFlag = response.argsList.associateBy { it.flag }

            val target = byFlag.getValue("-target")
            assertEquals("Generate JS files for the specified ECMA version.", target.description)
            assertEquals(CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_STRING, target.valueType)
            assertEquals(CompilerArgCategory.COMPILER_ARG_CATEGORY_STANDARD, target.category)
            assertEquals("{ es5, es2015 }", target.valueDescription)
            assertEquals("es5", target.defaultValue)
            assertFalse(target.hasShortName())

            val help = byFlag.getValue("-help")
            assertEquals("-h", help.shortName)
            assertEquals(CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_BOOLEAN, help.valueType)

            val perModule = byFlag.getValue("-Xir-per-module")
            assertEquals(CompilerArgCategory.COMPILER_ARG_CATEGORY_ADVANCED, perModule.category)

            val language = byFlag.getValue("-XXLanguage")
            assertEquals(CompilerArgCategory.COMPILER_ARG_CATEGORY_INTERNAL, language.category)
            assertEquals(CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_STRING_ARRAY, language.valueType)
            assertFalse(language.hasDefaultValue())

            assertTrue(byFlag.getValue("-Xuse-k2").isObsolete)
            assertEquals("-Xopt-in", byFlag.getValue("-opt-in").deprecatedName)
            assertFalse(byFlag.getValue("-ir-output-name").hasDelimiter())
        } finally {
            tempDir.toFile().deleteRecursively()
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
        val dist = assumeLocalKotlinDist()

        val tempDir = kotlin.io.path.createTempDirectory("kbox-grpc-test-success").toFile()
        try {
            val testFile = File(tempDir, "test.kt")
            testFile.writeText("fun hello(): String = \"world\"")

            val outDir = File(tempDir, "out")

            val response = stub.compile(compileRequest {
                compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                compilerJarFiles.addAll(dist.kotlincJarFiles.map { it.absolutePath })
                outputDir = outDir.absolutePath
                args.addAll(
                    listOf(
                        testFile.absolutePath,
                        "-Xir-produce-klib-dir",
                        "-libraries",
                        dist.jsStdlibFile.absolutePath,
                        "-ir-output-dir",
                        outDir.absolutePath,
                        "-ir-output-name",
                        "test"
                    )
                )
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
        val dist = assumeLocalKotlinDist()

        val tempDir = kotlin.io.path.createTempDirectory("kbox-grpc-test-errors").toFile()
        try {
            val testFile = File(tempDir, "test.kt")
            testFile.writeText("val x: Int = \"invalid type\"")

            val outDir = File(tempDir, "out")

            val response = stub.compile(compileRequest {
                compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                compilerJarFiles.addAll(dist.kotlincJarFiles.map { it.absolutePath })
                outputDir = outDir.absolutePath
                args.addAll(
                    listOf(
                        testFile.absolutePath,
                        "-Xir-produce-klib-dir",
                        "-libraries",
                        dist.jsStdlibFile.absolutePath,
                        "-ir-output-dir",
                        outDir.absolutePath,
                        "-ir-output-name",
                        "test"
                    )
                )
            })

            assertEquals("COMPILATION_ERROR", response.exitCode)
            assertEquals(1, response.exitCodeValue)
            assertTrue(response.diagnosticsList.isNotEmpty())

            val errorDiag = response.diagnosticsList.find { it.severity == DiagnosticSeverity.DIAGNOSTIC_SEVERITY_ERROR }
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
        val dist = assumeLocalKotlinDist()

        val tempDir = kotlin.io.path.createTempDirectory("kbox-grpc-concurrent").toFile()
        try {
            val jarPaths = dist.kotlincJarFiles.map { it.absolutePath }
            val jobs = (1..3).map { i ->
                async {
                    val testFile = File(tempDir, "test$i.kt")
                    testFile.writeText("fun test$i(): Int = $i")

                    val outDir = File(tempDir, "out$i")

                    stub.compile(compileRequest {
                        compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                        compilerJarFiles.addAll(jarPaths)
                        outputDir = outDir.absolutePath
                        args.addAll(
                            listOf(
                                testFile.absolutePath,
                                "-Xir-produce-klib-dir",
                                "-libraries",
                                dist.jsStdlibFile.absolutePath,
                                "-ir-output-dir",
                                outDir.absolutePath,
                                "-ir-output-name",
                                "test$i"
                            )
                        )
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
        val dist = assumeLocalKotlinDist()

        val tempDir = kotlin.io.path.createTempDirectory("kbox-grpc-two-stages").toFile()
        try {
            val sourceFile = File(tempDir, "main.kt")
            sourceFile.writeText("fun main() { println(\"hello\") }")

            val klibDir = File(tempDir, "build/klib")
            val jsDir = File(tempDir, "build/js")
            val jarPaths = dist.kotlincJarFiles.map { it.absolutePath }

            // Phase 1: KT -> JS KLIB
            val stage1Response = stub.compile(compileRequest {
                compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                compilerJarFiles.addAll(jarPaths)
                outputDir = klibDir.absolutePath
                args.addAll(
                    listOf(
                        sourceFile.absolutePath,
                        "-Xir-produce-klib-dir",
                        "-libraries",
                        dist.jsStdlibFile.absolutePath,
                        "-ir-output-dir",
                        klibDir.absolutePath,
                        "-ir-output-name",
                        "main"
                    )
                )
            })

            assertEquals("OK", stage1Response.exitCode)
            assertEquals(0, stage1Response.exitCodeValue)
            assertTrue(klibDir.exists())

            // Phase 2: KLIB -> JS
            val stage2Response = stub.compile(compileRequest {
                compilerTarget = CompilerTarget.COMPILER_TARGET_JS
                compilerJarFiles.addAll(jarPaths)
                outputDir = jsDir.absolutePath
                args.addAll(
                    listOf(
                        "-Xir-produce-js",
                        "-Xinclude=${klibDir.absolutePath}",
                        "-libraries",
                        dist.jsStdlibFile.absolutePath + File.pathSeparator + klibDir.absolutePath,
                        "-ir-output-dir",
                        jsDir.absolutePath,
                        "-ir-output-name",
                        "main"
                    )
                )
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

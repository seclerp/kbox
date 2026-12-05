package dev.kbox.daemon.compiler

import dev.kbox.daemon.fakeCompilerJar
import dev.kbox.daemon.toUrls
import org.jetbrains.kotlin.cli.common.arguments.Argument
import org.jetbrains.kotlin.cli.common.arguments.K2JSCompilerArguments
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class KotlinCompilerArgsReaderTest {
    @Test
    fun testReadsJsArgumentsFromCompilerJar() {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-args-reader")
        try {
            val args = KotlinCompilerArgsReader(fakeCompilerJar(tempDir).toUrls()).use { it.readJsArguments() }
            val byFlag = args.associateBy { it.flag }

            val target = byFlag.getValue("-target")
            assertEquals(CompilerArgValueType.STRING, target.valueType)
            assertEquals(CompilerArgCategory.STANDARD, target.category)
            assertEquals("Generate JS files for the specified ECMA version.", target.description)
            assertEquals("es5", target.defaultValue)

            val perModule = byFlag.getValue("-Xir-per-module")
            assertEquals(CompilerArgValueType.BOOLEAN, perModule.valueType)
            assertEquals(CompilerArgCategory.ADVANCED, perModule.category)
            assertEquals("false", perModule.defaultValue)

            val libraries = byFlag.getValue("-libraries")
            assertEquals(CompilerArgValueType.STRING, libraries.valueType)
            assertEquals(":", libraries.delimiter)
            assertTrue(libraries.description.isNotEmpty())

            val help = byFlag.getValue("-help")
            assertEquals("-h", help.shortName)

            assertTrue(byFlag.getValue("-Xuse-k2").isObsolete)
            assertFalse(target.isObsolete)
            assertEquals("plugin-a.jar,plugin-b.jar", byFlag.getValue("-Xplugin").defaultValue)
        } finally {
            tempDir.toFile().deleteRecursively()
        }
    }

    @Test
    fun testMatchesDirectExtraction() {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-args-reader-direct")
        try {
            val fromJar = KotlinCompilerArgsReader(fakeCompilerJar(tempDir).toUrls()).use { it.readJsArguments() }
            val direct = CompilerArgsExtractor.extract(
                K2JSCompilerArguments::class.java,
                Argument::class.java,
                K2JSCompilerArguments()
            )
            assertEquals(direct, fromJar)
        } finally {
            tempDir.toFile().deleteRecursively()
        }
    }

    @Test
    fun testJarWithoutArgumentsClassFails() {
        val tempDir = kotlin.io.path.createTempDirectory("kbox-test-args-reader-missing")
        try {
            // Only the annotation is packed; the isolated classloader must not see the test classpath fakes.
            val jars = fakeCompilerJar(tempDir, classes = listOf(Argument::class.java))
            KotlinCompilerArgsReader(jars.toUrls()).use { reader ->
                assertFailsWith<ClassNotFoundException> { reader.readJsArguments() }
            }
        } finally {
            tempDir.toFile().deleteRecursively()
        }
    }
}

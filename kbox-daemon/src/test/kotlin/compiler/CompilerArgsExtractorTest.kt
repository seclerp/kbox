package dev.kbox.daemon.compiler

import org.jetbrains.kotlin.cli.common.arguments.Argument
import org.jetbrains.kotlin.cli.common.arguments.K2JSCompilerArguments
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class CompilerArgsExtractorTest {
    private val args = CompilerArgsExtractor.extract(
        K2JSCompilerArguments::class.java,
        Argument::class.java,
        K2JSCompilerArguments()
    )

    private fun arg(flag: String): CompilerArgInfo =
        args.singleOrNull { it.flag == flag } ?: error("Flag $flag not found in ${args.map { it.flag }}")

    @Test
    fun testCollectsFieldsFromWholeHierarchy() {
        assertEquals(
            setOf(
                "-help", "-version", "-verbose",
                "-language-version", "-opt-in", "-Xplugin", "-XXLanguage", "-Xuse-k2", "-Xfake-int-option", "-target",
                "-libraries", "-ir-output-name", "-Xir-per-module", "-Xinclude"
            ),
            args.map { it.flag }.toSet()
        )
    }

    @Test
    fun testFlagsAreUniqueAndSorted() {
        val flags = args.map { it.flag }
        assertEquals(flags.distinct(), flags)
        assertEquals(flags.sorted(), flags)
    }

    @Test
    fun testMostDerivedDeclarationWins() {
        val target = arg("-target")
        assertEquals("Generate JS files for the specified ECMA version.", target.description)
        assertEquals("{ es5, es2015 }", target.valueDescription)
        assertEquals("es5", target.defaultValue)
    }

    @Test
    fun testValueTypes() {
        assertEquals(CompilerArgValueType.BOOLEAN, arg("-help").valueType)
        assertEquals(CompilerArgValueType.BOOLEAN, arg("-Xir-per-module").valueType)
        assertEquals(CompilerArgValueType.STRING, arg("-target").valueType)
        assertEquals(CompilerArgValueType.STRING, arg("-libraries").valueType)
        assertEquals(CompilerArgValueType.STRING_ARRAY, arg("-opt-in").valueType)
        assertEquals(CompilerArgValueType.STRING_ARRAY, arg("-Xplugin").valueType)
        assertEquals(CompilerArgValueType.OTHER, arg("-Xfake-int-option").valueType)
    }

    @Test
    fun testCategories() {
        assertEquals(CompilerArgCategory.STANDARD, arg("-target").category)
        assertEquals(CompilerArgCategory.STANDARD, arg("-help").category)
        assertEquals(CompilerArgCategory.ADVANCED, arg("-Xir-per-module").category)
        assertEquals(CompilerArgCategory.INTERNAL, arg("-XXLanguage").category)
    }

    @Test
    fun testObsoleteArgumentsAreIncluded() {
        assertTrue(arg("-Xuse-k2").isObsolete)
        assertFalse(arg("-Xir-per-module").isObsolete)
    }

    @Test
    fun testAttributes() {
        val help = arg("-help")
        assertEquals("-h", help.shortName)
        assertEquals("Print a synopsis of standard options.", help.description)

        val optIn = arg("-opt-in")
        assertEquals("-Xopt-in", optIn.deprecatedName)
        assertEquals("<fq.name>", optIn.valueDescription)

        assertEquals(":", arg("-libraries").delimiter)
        assertEquals(",", arg("-Xir-per-module").delimiter)
    }

    @Test
    fun testEmptyAttributesBecomeNull() {
        val outputName = arg("-ir-output-name")
        assertNull(outputName.shortName)
        assertNull(outputName.deprecatedName)
        assertNull(outputName.valueDescription)
        assertNull(outputName.delimiter)
    }

    @Test
    fun testDefaults() {
        assertEquals("false", arg("-help").defaultValue)
        assertEquals("42", arg("-Xfake-int-option").defaultValue)
        assertEquals("plugin-a.jar,plugin-b.jar", arg("-Xplugin").defaultValue)
        assertEquals("a.klib;b.klib", arg("-Xinclude").defaultValue)
        assertNull(arg("-language-version").defaultValue)
        assertNull(arg("-opt-in").defaultValue)
    }

    @Test
    fun testNoDefaultsInstance() {
        val withoutDefaults = CompilerArgsExtractor.extract(
            K2JSCompilerArguments::class.java,
            Argument::class.java,
            null
        )
        assertEquals(args.map { it.flag }, withoutDefaults.map { it.flag })
        assertTrue(withoutDefaults.all { it.defaultValue == null })
    }

    @Test
    fun testToleratesAnnotationWithoutOptionalAttributes() {
        val legacy = CompilerArgsExtractor.extract(
            LegacyArguments::class.java,
            LegacyArgument::class.java,
            LegacyArguments()
        )
        assertEquals(listOf("-Xlegacy-flag", "-legacy"), legacy.map { it.flag })

        val flag = legacy.first { it.flag == "-legacy" }
        assertEquals("Legacy flag.", flag.description)
        assertEquals("-l", flag.shortName)
        assertNull(flag.deprecatedName)
        assertNull(flag.delimiter)
        assertNull(flag.valueDescription)
        assertFalse(flag.isObsolete)
        assertEquals(CompilerArgValueType.STRING, flag.valueType)
        assertEquals("legacy", flag.defaultValue)

        val advanced = legacy.first { it.flag == "-Xlegacy-flag" }
        assertEquals("", advanced.description)
        assertEquals(CompilerArgCategory.ADVANCED, advanced.category)
    }

    @Test
    fun testAnnotationWithoutValueFails() {
        assertFailsWith<IllegalArgumentException> {
            CompilerArgsExtractor.extract(NoValueArguments::class.java, NoValueArgument::class.java, null)
        }
    }

    @Retention(AnnotationRetention.RUNTIME)
    @Target(AnnotationTarget.FIELD)
    annotation class LegacyArgument(
        val value: String,
        val shortName: String = "",
        val description: String = ""
    )

    class LegacyArguments {
        @LegacyArgument(value = "-legacy", shortName = "-l", description = "Legacy flag.")
        var legacy: String? = "legacy"

        @LegacyArgument(value = "-Xlegacy-flag")
        var legacyFlag: Boolean = false

        var notAnArgument: String? = "ignored"
    }

    @Retention(AnnotationRetention.RUNTIME)
    @Target(AnnotationTarget.FIELD)
    annotation class NoValueArgument(val flag: String)

    class NoValueArguments {
        @NoValueArgument(flag = "-broken")
        var broken: Boolean = false
    }
}

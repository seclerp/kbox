package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilerArgCategory
import dev.kbox.daemon.compiler.CompilerArgInfo
import dev.kbox.daemon.compiler.CompilerArgValueType
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class CompilerArgMapperTest {
    @Test
    fun testValueTypeToProto() {
        assertEquals(
            dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_BOOLEAN,
            CompilerArgValueType.BOOLEAN.toProto()
        )
        assertEquals(
            dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_STRING,
            CompilerArgValueType.STRING.toProto()
        )
        assertEquals(
            dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_STRING_ARRAY,
            CompilerArgValueType.STRING_ARRAY.toProto()
        )
        assertEquals(
            dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_OTHER,
            CompilerArgValueType.OTHER.toProto()
        )
    }

    @Test
    fun testCategoryToProto() {
        assertEquals(
            dev.kbox.daemon.proto.CompilerArgCategory.COMPILER_ARG_CATEGORY_STANDARD,
            CompilerArgCategory.STANDARD.toProto()
        )
        assertEquals(
            dev.kbox.daemon.proto.CompilerArgCategory.COMPILER_ARG_CATEGORY_ADVANCED,
            CompilerArgCategory.ADVANCED.toProto()
        )
        assertEquals(
            dev.kbox.daemon.proto.CompilerArgCategory.COMPILER_ARG_CATEGORY_INTERNAL,
            CompilerArgCategory.INTERNAL.toProto()
        )
    }

    @Test
    fun testCompilerArgInfoWithAllFieldsToProto() {
        val info = CompilerArgInfo(
            flag = "-opt-in",
            description = "Enable API usages that require opt-in.",
            shortName = "-o",
            deprecatedName = "-Xopt-in",
            valueDescription = "<fq.name>",
            delimiter = ",",
            isObsolete = true,
            valueType = CompilerArgValueType.STRING_ARRAY,
            category = CompilerArgCategory.STANDARD,
            defaultValue = "a,b"
        )

        val proto = info.toProto()
        assertEquals("-opt-in", proto.flag)
        assertEquals("Enable API usages that require opt-in.", proto.description)
        assertTrue(proto.hasShortName())
        assertEquals("-o", proto.shortName)
        assertTrue(proto.hasDeprecatedName())
        assertEquals("-Xopt-in", proto.deprecatedName)
        assertTrue(proto.hasValueDescription())
        assertEquals("<fq.name>", proto.valueDescription)
        assertTrue(proto.hasDelimiter())
        assertEquals(",", proto.delimiter)
        assertTrue(proto.isObsolete)
        assertEquals(dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_STRING_ARRAY, proto.valueType)
        assertEquals(dev.kbox.daemon.proto.CompilerArgCategory.COMPILER_ARG_CATEGORY_STANDARD, proto.category)
        assertTrue(proto.hasDefaultValue())
        assertEquals("a,b", proto.defaultValue)
    }

    @Test
    fun testCompilerArgInfoOptionalFieldsUnsetWhenAbsent() {
        val info = CompilerArgInfo(
            flag = "-Xir-per-module",
            description = "Generate one .js file per module.",
            valueType = CompilerArgValueType.BOOLEAN
        )

        val proto = info.toProto()
        assertEquals("-Xir-per-module", proto.flag)
        assertFalse(proto.hasShortName())
        assertFalse(proto.hasDeprecatedName())
        assertFalse(proto.hasValueDescription())
        assertFalse(proto.hasDelimiter())
        assertFalse(proto.hasDefaultValue())
        assertFalse(proto.isObsolete)
        assertEquals(dev.kbox.daemon.proto.CompilerArgValueType.COMPILER_ARG_VALUE_TYPE_BOOLEAN, proto.valueType)
        assertEquals(dev.kbox.daemon.proto.CompilerArgCategory.COMPILER_ARG_CATEGORY_ADVANCED, proto.category)
    }
}

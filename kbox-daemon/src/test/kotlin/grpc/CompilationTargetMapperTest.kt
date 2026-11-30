package dev.kbox.daemon.grpc

import dev.kbox.daemon.compiler.CompilerTarget
import dev.kbox.daemon.proto.CompilerTarget as ProtoCompilerTarget
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class CompilationTargetMapperTest {

    @Test
    fun testToTargetOrNullMapping() {
        assertEquals(CompilerTarget.JS, ProtoCompilerTarget.COMPILER_TARGET_JS.toTargetOrNull())
        assertNull(ProtoCompilerTarget.COMPILER_TARGET_UNSPECIFIED.toTargetOrNull())
        assertNull(ProtoCompilerTarget.UNRECOGNIZED.toTargetOrNull())
    }
}

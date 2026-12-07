package dev.kbox.session.runner.dynamic

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

class DynamicTest {

    // Target sample classes to test dynamic proxying
    class SampleTarget(val prefix: String) {
        companion object {
            @JvmField
            var STATIC_VALUE = 42

            @JvmStatic
            fun computeStatic(a: Int, b: Int): Int = a + b
        }

        fun greet(name: String): String = "$prefix, $name!"

        fun getChild(): SampleChild = SampleChild("child-$prefix")

        fun executeCallback(callback: SampleCallbackTarget, message: String): String {
            return callback.onEvent(SampleEventTarget(message))
        }
    }

    class SampleChild(val id: String)

    interface SampleCallbackTarget {
        fun onEvent(event: SampleEventTarget): String
    }

    class SampleEventTarget(val data: String)

    // Dynamic facades
    @DynamicType("dev.kbox.session.runner.dynamic.DynamicTest\$SampleTarget")
    interface SampleTargetFacade {
        fun greet(name: String): String
        fun getChild(): SampleChildFacade
        fun executeCallback(callback: Any, message: String): String

        @DynamicMethod(name = "greet")
        fun customGreet(name: String): String
    }

    @DynamicType("dev.kbox.session.runner.dynamic.DynamicTest\$SampleTarget")
    interface SampleTargetStaticFacade {
        @DynamicField(name = "STATIC_VALUE", isStatic = true)
        fun getStaticValue(): Int

        @DynamicMethod(isStatic = true)
        fun computeStatic(a: Int, b: Int): Int
    }

    @DynamicType("dev.kbox.session.runner.dynamic.DynamicTest\$SampleChild")
    interface SampleChildFacade {
        @DynamicField(name = "id")
        fun getId(): String
    }

    @DynamicType("dev.kbox.session.runner.dynamic.DynamicTest\$SampleCallbackTarget")
    interface DynamicCallbackFacade {
        fun onEvent(event: DynamicEventFacade): String
    }

    @DynamicType("dev.kbox.session.runner.dynamic.DynamicTest\$SampleEventTarget")
    interface DynamicEventFacade {
        @DynamicField(name = "data")
        fun getData(): String
    }

    @Test
    fun testInstanceCreationAndMethodInvocation() {
        val context = DynamicContext(javaClass.classLoader)
        val facade: SampleTargetFacade = context.createInstance("Hello")

        assertEquals("Hello, World!", facade.greet("World"))
        assertEquals("Hello, Alice!", facade.customGreet("Alice"))
    }

    @Test
    fun testStaticMethodsAndFields() {
        val context = DynamicContext(javaClass.classLoader)
        val staticFacade: SampleTargetStaticFacade = context.wrapStatic()

        assertEquals(42, staticFacade.getStaticValue())
        assertEquals(15, staticFacade.computeStatic(7, 8))
    }

    @Test
    fun testAutoWrappingReturnTypes() {
        val context = DynamicContext(javaClass.classLoader)
        val facade: SampleTargetFacade = context.createInstance("parent")

        val childFacade: SampleChildFacade = facade.getChild()
        assertNotNull(childFacade)
        assertEquals("child-parent", childFacade.getId())
    }

    @Test
    fun testCallbackImplementationAndAutoWrappingArguments() {
        val context = DynamicContext(javaClass.classLoader)
        val facade: SampleTargetFacade = context.createInstance("Host")

        var receivedData: String? = null
        val callbackProxy = context.implementCallback<DynamicCallbackFacade>(object : DynamicCallbackFacade {
            override fun onEvent(event: DynamicEventFacade): String {
                receivedData = event.getData()
                return "Handled: $receivedData"
            }
        })

        val result = facade.executeCallback(callbackProxy, "test-event-payload")
        assertEquals("Handled: test-event-payload", result)
        assertEquals("test-event-payload", receivedData)
    }

    @Test
    fun testFacadeUnwrappingAndIdentity() {
        val context = DynamicContext(javaClass.classLoader)
        val rawInstance = SampleTarget("Hi")
        val facade1: SampleTargetFacade = context.wrap(rawInstance)
        val facade2: SampleTargetFacade = context.wrap(rawInstance)

        assertTrue(facade1 is DynamicFacade)
        assertEquals(rawInstance, (facade1 as DynamicFacade).dynamicTarget)
        assertEquals(rawInstance, context.unwrapTarget(facade1))
        assertEquals(facade1, facade2)
        assertEquals(rawInstance.hashCode(), facade1.hashCode())
        assertTrue(facade1.toString().contains("DynamicFacade"))
    }
}

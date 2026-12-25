package com.openmirror.server

import android.graphics.SurfaceTexture
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLExt
import android.opengl.EGLSurface
import android.opengl.GLES11Ext
import android.opengl.GLES20
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Android 14 allows only one VirtualDisplay per MediaProjection token. A
 * single VirtualDisplay renders into a SurfaceTexture and this EGL pass fans
 * each frame out to every encoder input surface (USB and LAN stay separate
 * MediaCodec instances with independent bitrate control).
 */
internal class SurfaceFanout(width: Int, height: Int) {
    private val thread = HandlerThread("OpenMirrorFanout").also { it.start() }
    private val handler = Handler(thread.looper)

    private var display: EGLDisplay = EGL14.EGL_NO_DISPLAY
    private var config: EGLConfig? = null
    private var context: EGLContext = EGL14.EGL_NO_CONTEXT
    private var scratch: EGLSurface? = null
    private var surfaceTexture: SurfaceTexture? = null
    private var textureId = 0
    private var program = 0
    private var positionLoc = 0
    private var texCoordLoc = 0
    private var matrixLoc = 0
    private var textureLoc = 0
    private var released = false
    private var sourceWidth = width
    private var sourceHeight = height
    private val quad: FloatBuffer = floatBuffer(-1f, -1f, 1f, -1f, -1f, 1f, 1f, 1f)
    private val texCoords: FloatBuffer = floatBuffer(0f, 0f, 1f, 0f, 0f, 1f, 1f, 1f)
    private val texMatrix = FloatArray(16)
    private val targets = LinkedHashMap<Any, Target>()

    var inputSurface: Surface? = null
        private set

    private class Target(
        val surface: Surface,
        var width: Int,
        var height: Int,
        val eglSurface: EGLSurface?,
    )

    init {
        val latch = CountDownLatch(1)
        var error: Throwable? = null
        handler.post {
            try {
                initGl()
            } catch (t: Throwable) {
                error = t
                Log.e(TAG, "init failed", t)
            } finally {
                latch.countDown()
            }
        }
        if (!latch.await(5, TimeUnit.SECONDS)) {
            thread.quitSafely()
            throw IllegalStateException("SurfaceFanout init timed out")
        }
        error?.let {
            thread.quitSafely()
            throw IllegalStateException("SurfaceFanout init failed", it)
        }
        if (inputSurface == null) {
            thread.quitSafely()
            throw IllegalStateException("SurfaceFanout did not create an input surface")
        }
    }

    private fun initGl() {
        display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        check(display != EGL14.EGL_NO_DISPLAY) { "no EGL display" }
        val version = IntArray(2)
        check(EGL14.eglInitialize(display, version, 0, version, 1)) { "eglInitialize failed" }
        val chosen = chooseConfig(recordable = true) ?: chooseConfig(recordable = false)
        checkNotNull(chosen) { "no EGL config" }
        config = chosen
        val ctxAttribs = intArrayOf(
            EGL14.EGL_CONTEXT_CLIENT_VERSION, 2,
            EGL14.EGL_NONE,
        )
        context = EGL14.eglCreateContext(display, chosen, EGL14.EGL_NO_CONTEXT, ctxAttribs, 0)
        check(context != EGL14.EGL_NO_CONTEXT) { "eglCreateContext failed" }

        val pbAttribs = intArrayOf(
            EGL14.EGL_WIDTH, 1,
            EGL14.EGL_HEIGHT, 1,
            EGL14.EGL_NONE,
        )
        val pb = EGL14.eglCreatePbufferSurface(display, chosen, pbAttribs, 0)
        check(pb != null && pb != EGL14.EGL_NO_SURFACE) { "eglCreatePbufferSurface failed" }
        scratch = pb
        check(EGL14.eglMakeCurrent(display, pb, pb, context)) { "eglMakeCurrent scratch failed" }

        val tex = IntArray(1)
        GLES20.glGenTextures(1, tex, 0)
        check(tex[0] != 0) { "glGenTextures failed" }
        textureId = tex[0]
        GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, textureId)
        GLES20.glTexParameteri(
            GLES11Ext.GL_TEXTURE_EXTERNAL_OES,
            GLES20.GL_TEXTURE_MIN_FILTER,
            GLES20.GL_LINEAR,
        )
        GLES20.glTexParameteri(
            GLES11Ext.GL_TEXTURE_EXTERNAL_OES,
            GLES20.GL_TEXTURE_MAG_FILTER,
            GLES20.GL_LINEAR,
        )
        GLES20.glTexParameteri(
            GLES11Ext.GL_TEXTURE_EXTERNAL_OES,
            GLES20.GL_TEXTURE_WRAP_S,
            GLES20.GL_CLAMP_TO_EDGE,
        )
        GLES20.glTexParameteri(
            GLES11Ext.GL_TEXTURE_EXTERNAL_OES,
            GLES20.GL_TEXTURE_WRAP_T,
            GLES20.GL_CLAMP_TO_EDGE,
        )

        val st = SurfaceTexture(textureId)
        st.setDefaultBufferSize(sourceWidth, sourceHeight)
        st.setOnFrameAvailableListener({ drawFrame() }, handler)
        surfaceTexture = st
        inputSurface = Surface(st)

        program = linkProgram(VERTEX_SHADER, FRAGMENT_SHADER)
        positionLoc = GLES20.glGetAttribLocation(program, "aPosition")
        texCoordLoc = GLES20.glGetAttribLocation(program, "aTexCoord")
        matrixLoc = GLES20.glGetUniformLocation(program, "uTexMatrix")
        textureLoc = GLES20.glGetUniformLocation(program, "sTexture")
        check(positionLoc >= 0 && texCoordLoc >= 0 && matrixLoc >= 0 && textureLoc >= 0) {
            "fanout shader locations missing"
        }
    }

    private fun chooseConfig(recordable: Boolean): EGLConfig? {
        val attrs = buildList {
            add(EGL14.EGL_RED_SIZE); add(8)
            add(EGL14.EGL_GREEN_SIZE); add(8)
            add(EGL14.EGL_BLUE_SIZE); add(8)
            add(EGL14.EGL_RENDERABLE_TYPE); add(EGL14.EGL_OPENGL_ES2_BIT)
            add(EGL14.EGL_SURFACE_TYPE); add(EGL14.EGL_WINDOW_BIT or EGL14.EGL_PBUFFER_BIT)
            if (recordable) {
                add(EGL_RECORDABLE_ANDROID); add(1)
            }
            add(EGL14.EGL_NONE)
        }.toIntArray()
        val configs = arrayOfNulls<EGLConfig>(1)
        val count = IntArray(1)
        if (!EGL14.eglChooseConfig(display, attrs, 0, configs, 0, 1, count, 0) || count[0] == 0) {
            return null
        }
        return configs[0]
    }

    /** Attach or replace an encoder's input surface; frames scale to width x height. */
    fun setTarget(key: Any, surface: Surface, width: Int, height: Int): Boolean {
        val latch = CountDownLatch(1)
        val attached = BooleanArray(1)
        val posted = handler.post {
            try {
                if (released) return@post
                val existing = targets[key]
                if (existing != null && existing.surface === surface) {
                    existing.width = width
                    existing.height = height
                    attached[0] = true
                    return@post
                }
                val cfg = config ?: return@post
                val created = try {
                    EGL14.eglCreateWindowSurface(
                        display,
                        cfg,
                        surface,
                        intArrayOf(EGL14.EGL_NONE),
                        0,
                    )
                } catch (t: Throwable) {
                    Log.w(TAG, "eglCreateWindowSurface failed: ${t.javaClass.simpleName}: ${t.message}")
                    null
                }
                if (existing?.eglSurface != null && existing.eglSurface != EGL14.EGL_NO_SURFACE) {
                    EGL14.eglDestroySurface(display, existing.eglSurface)
                }
                if (created == null || created == EGL14.EGL_NO_SURFACE) {
                    targets.remove(key)
                    Log.w(TAG, "encoder target rejected by EGL")
                    return@post
                }
                targets[key] = Target(surface, width, height, created)
                attached[0] = true
            } finally {
                latch.countDown()
            }
        }
        if (!posted) return false
        if (!latch.await(2, TimeUnit.SECONDS)) {
            Log.w(TAG, "setTarget timed out")
            return false
        }
        return attached[0]
    }

    fun removeTarget(key: Any) {
        handler.post {
            val existing = targets.remove(key) ?: return@post
            if (existing.eglSurface != null && existing.eglSurface != EGL14.EGL_NO_SURFACE) {
                EGL14.eglDestroySurface(display, existing.eglSurface)
            }
        }
    }

    fun resize(width: Int, height: Int) {
        handler.post {
            if (released) return@post
            sourceWidth = width
            sourceHeight = height
            surfaceTexture?.setDefaultBufferSize(width, height)
        }
    }

    private fun drawFrame() {
        if (released) return
        val st = surfaceTexture ?: return
        val makeCurrentSurface = scratch
        if (makeCurrentSurface == null ||
            makeCurrentSurface == EGL14.EGL_NO_SURFACE ||
            !EGL14.eglMakeCurrent(display, makeCurrentSurface, makeCurrentSurface, context)
        ) {
            Log.w(TAG, "no GL surface for frame")
            return
        }
        try {
            st.updateTexImage()
        } catch (t: Throwable) {
            Log.w(TAG, "updateTexImage failed: ${t.javaClass.simpleName}: ${t.message}")
            return
        }
        st.getTransformMatrix(texMatrix)
        val timestampNs = st.timestamp
        if (targets.isEmpty()) return

        for (target in targets.values.toList()) {
            val eglSurface = target.eglSurface ?: continue
            if (eglSurface == EGL14.EGL_NO_SURFACE) continue
            if (!EGL14.eglMakeCurrent(display, eglSurface, eglSurface, context)) {
                Log.w(TAG, "eglMakeCurrent target failed, dropping target")
                dropTarget(target)
                continue
            }
            GLES20.glViewport(0, 0, target.width, target.height)
            GLES20.glClearColor(0f, 0f, 0f, 1f)
            GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)
            GLES20.glUseProgram(program)
            GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, textureId)
            GLES20.glUniform1i(textureLoc, 0)
            GLES20.glUniformMatrix4fv(matrixLoc, 1, false, texMatrix, 0)
            GLES20.glEnableVertexAttribArray(positionLoc)
            GLES20.glVertexAttribPointer(positionLoc, 2, GLES20.GL_FLOAT, false, 0, quad)
            GLES20.glEnableVertexAttribArray(texCoordLoc)
            GLES20.glVertexAttribPointer(texCoordLoc, 2, GLES20.GL_FLOAT, false, 0, texCoords)
            GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)
            GLES20.glDisableVertexAttribArray(positionLoc)
            GLES20.glDisableVertexAttribArray(texCoordLoc)
            EGLExt.eglPresentationTimeANDROID(display, eglSurface, timestampNs)
            if (!EGL14.eglSwapBuffers(display, eglSurface)) {
                Log.w(TAG, "eglSwapBuffers failed, dropping target: 0x${Integer.toHexString(EGL14.eglGetError())}")
                dropTarget(target)
            }
        }
    }

    private fun dropTarget(target: Target) {
        val entry = targets.entries.firstOrNull { it.value === target } ?: return
        targets.remove(entry.key)
        if (target.eglSurface != null && target.eglSurface != EGL14.EGL_NO_SURFACE) {
            EGL14.eglDestroySurface(display, target.eglSurface)
        }
    }

    fun release() {
        val latch = CountDownLatch(1)
        handler.post {
            if (!released) {
                released = true
                try {
                    surfaceTexture?.setOnFrameAvailableListener(null)
                    for (target in targets.values) {
                        val es = target.eglSurface
                        if (es != null && es != EGL14.EGL_NO_SURFACE) {
                            EGL14.eglDestroySurface(display, es)
                        }
                    }
                    targets.clear()
                    val pb = scratch
                    if (pb != null && pb != EGL14.EGL_NO_SURFACE) {
                        EGL14.eglDestroySurface(display, pb)
                    }
                    scratch = null
                    surfaceTexture?.release()
                    surfaceTexture = null
                    inputSurface?.release()
                    inputSurface = null
                    if (display != EGL14.EGL_NO_DISPLAY) {
                        if (context != EGL14.EGL_NO_CONTEXT) {
                            EGL14.eglMakeCurrent(
                                display,
                                EGL14.EGL_NO_SURFACE,
                                EGL14.EGL_NO_SURFACE,
                                EGL14.EGL_NO_CONTEXT,
                            )
                            EGL14.eglDestroyContext(display, context)
                        }
                        EGL14.eglTerminate(display)
                    }
                } catch (t: Throwable) {
                    Log.w(TAG, "release failed: ${t.javaClass.simpleName}: ${t.message}")
                }
            }
            latch.countDown()
        }
        latch.await(2, TimeUnit.SECONDS)
        thread.quitSafely()
    }

    private fun linkProgram(vertexSource: String, fragmentSource: String): Int {
        val vs = compileShader(GLES20.GL_VERTEX_SHADER, vertexSource)
        val fs = compileShader(GLES20.GL_FRAGMENT_SHADER, fragmentSource)
        val p = GLES20.glCreateProgram()
        check(p != 0) { "glCreateProgram failed" }
        GLES20.glAttachShader(p, vs)
        GLES20.glAttachShader(p, fs)
        GLES20.glLinkProgram(p)
        val linked = IntArray(1)
        GLES20.glGetProgramiv(p, GLES20.GL_LINK_STATUS, linked, 0)
        GLES20.glDeleteShader(vs)
        GLES20.glDeleteShader(fs)
        check(linked[0] == GLES20.GL_TRUE) { "shader link failed: ${GLES20.glGetProgramInfoLog(p)}" }
        return p
    }

    private fun compileShader(type: Int, source: String): Int {
        val shader = GLES20.glCreateShader(type)
        check(shader != 0) { "glCreateShader failed" }
        GLES20.glShaderSource(shader, source)
        GLES20.glCompileShader(shader)
        val compiled = IntArray(1)
        GLES20.glGetShaderiv(shader, GLES20.GL_COMPILE_STATUS, compiled, 0)
        check(compiled[0] == GLES20.GL_TRUE) { "shader compile failed: ${GLES20.glGetShaderInfoLog(shader)}" }
        return shader
    }

    private fun floatBuffer(vararg values: Float): FloatBuffer =
        ByteBuffer.allocateDirect(values.size * 4)
            .order(ByteOrder.nativeOrder())
            .asFloatBuffer()
            .apply {
                put(values)
                position(0)
            }

    companion object {
        private const val TAG = "OpenMirrorFanout"
        private const val EGL_RECORDABLE_ANDROID = 0x3142

        private const val VERTEX_SHADER = """
            attribute vec4 aPosition;
            attribute vec4 aTexCoord;
            uniform mat4 uTexMatrix;
            varying vec2 vTexCoord;
            void main() {
                gl_Position = aPosition;
                vTexCoord = (uTexMatrix * aTexCoord).xy;
            }
        """

        private const val FRAGMENT_SHADER = """
            #extension GL_OES_EGL_image_external : require
            precision mediump float;
            varying vec2 vTexCoord;
            uniform samplerExternalOES sTexture;
            void main() {
                gl_FragColor = texture2D(sTexture, vTexCoord);
            }
        """
    }
}

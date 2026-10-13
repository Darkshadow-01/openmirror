package com.openmirror.companion

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.util.Log

/**
 * mDNS advertiser — advertises this device as an OpenMirror companion
 * on the local network via _openmirror._tcp.local.
 */
class MdnsAdvertiser(private val context: Context) {
    private val nsdManager = context.getSystemService(Context.NSD_SERVICE) as NsdManager
    private var registrationListener: NsdManager.RegistrationListener? = null
    private var isRegistered = false
    private var autoStop: android.os.Handler? = null

    fun advertise(port: Int, nickname: String = "") {
        val serviceInfo = NsdServiceInfo().apply {
            serviceName = "OpenMirror"
            serviceType = "_openmirror._tcp"
            setPort(port)

            // TXT records — minimal, no device metadata
            setAttribute("version", "0.2.0")
            if (nickname.isNotBlank()) {
                setAttribute("nick", nickname)
            }
        }

        registrationListener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(info: NsdServiceInfo) {
                Log.i(TAG, "mDNS registered: ${info.serviceName}")
                isRegistered = true
            }

            override fun onRegistrationFailed(info: NsdServiceInfo, errorCode: Int) {
                Log.e(TAG, "mDNS registration failed: $errorCode")
            }

            override fun onServiceUnregistered(info: NsdServiceInfo) {
                Log.i(TAG, "mDNS unregistered")
                isRegistered = false
            }

            override fun onUnregistrationFailed(info: NsdServiceInfo, errorCode: Int) {
                Log.e(TAG, "mDNS unregistration failed: $errorCode")
            }
        }

        try {
            nsdManager.registerService(serviceInfo, NsdManager.PROTOCOL_DNS_SD, registrationListener)
        } catch (e: Exception) {
            Log.e(TAG, "mDNS registration error", e)
        }
    }

    /** Schedule automatic unregistration after timeoutMs. Prevents stale mDNS if process hangs. */
    fun stopAfter(timeoutMs: Long) {
        autoStop?.removeCallbacksAndMessages(null)
        autoStop = android.os.Handler(android.os.Looper.getMainLooper()).apply {
            postDelayed({ unadvertise() }, timeoutMs)
        }
    }

    fun unadvertise() {
        autoStop?.removeCallbacksAndMessages(null)
        autoStop = null
        registrationListener?.let {
            try {
                nsdManager.unregisterService(it)
            } catch (e: Exception) {
                Log.e(TAG, "mDNS unregistration error", e)
            }
        }
    }

    companion object {
        private const val TAG = "MdnsAdvertiser"
    }
}

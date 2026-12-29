package com.openmirror.server

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.util.Log

/**
 * Android mDNS advertisement adapter (PHASE_2 §1) via platform NsdManager.
 * The TXT contract lives in LanDiscovery.kt and is unit-tested; this class
 * only registers `_openmirror._tcp.` on [LanAdvertisement.port] with those
 * attributes.
 */
internal class MdnsAdvertiser(
    context: Context,
    private val advertisement: LanAdvertisement,
) {
    private val nsdManager = context.getSystemService(Context.NSD_SERVICE) as? NsdManager
    @Volatile private var listener: NsdManager.RegistrationListener? = null

    fun start(): Boolean {
        val txt = lanTxtRecords(advertisement) ?: return false
        val manager = nsdManager ?: return false
        if (listener != null) return true
        val info = NsdServiceInfo().apply {
            serviceName = MDNS_SERVICE_NAME
            serviceType = MDNS_SERVICE_TYPE
            port = advertisement.port
            for ((key, value) in txt) setAttribute(key, value)
        }
        val registration = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(registered: NsdServiceInfo) {
                Log.i(TAG, "mDNS registered: ${registered.serviceName}")
            }

            override fun onRegistrationFailed(failed: NsdServiceInfo, errorCode: Int) {
                Log.w(TAG, "mDNS registration failed: $errorCode")
            }

            override fun onServiceUnregistered(unregistered: NsdServiceInfo) {}

            override fun onUnregistrationFailed(info: NsdServiceInfo, errorCode: Int) {
                Log.w(TAG, "mDNS unregistration failed: $errorCode")
            }
        }
        listener = registration
        return try {
            manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, registration)
            true
        } catch (e: IllegalArgumentException) {
            listener = null
            Log.w(TAG, "mDNS register rejected: ${e.message}")
            false
        }
    }

    fun stop() {
        val registration = listener ?: return
        listener = null
        try {
            nsdManager?.unregisterService(registration)
        } catch (_: IllegalArgumentException) {
        }
    }

    companion object {
        private const val TAG = "OpenMirrorMdns"
    }
}

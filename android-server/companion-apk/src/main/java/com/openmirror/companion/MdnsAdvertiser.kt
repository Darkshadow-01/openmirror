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

    fun advertise(port: Int) {
        val serviceInfo = NsdServiceInfo().apply {
            serviceName = "OpenMirror-${android.os.Build.MODEL}"
            serviceType = "_openmirror._tcp"
            setPort(port)

            // TXT records
            setAttribute("version", "0.1.0")
            setAttribute("caps", "android-rw")
            setAttribute("model", android.os.Build.MODEL)
            setAttribute("sdk", android.os.Build.VERSION.SDK_INT.toString())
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

    fun unadvertise() {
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

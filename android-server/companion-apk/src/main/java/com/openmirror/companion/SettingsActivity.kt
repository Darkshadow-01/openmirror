package com.openmirror.companion

import android.app.Activity
import android.content.Context
import android.os.Bundle
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.SeekBar
import android.widget.Spinner
import android.widget.TextView
import android.widget.Toast

class SettingsActivity : Activity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_settings)

        val prefs = getSharedPreferences("openmirror_settings", Context.MODE_PRIVATE)

        // Nickname
        val nicknameInput = findViewById<EditText>(R.id.nicknameInput)
        nicknameInput.setText(prefs.getString("nickname", ""))

        // Resolution
        val resolutionSpinner = findViewById<Spinner>(R.id.resolutionSpinner)
        val resolutions = arrayOf("Auto", "720p", "1080p", "1440p")
        val adapter = ArrayAdapter(this, android.R.layout.simple_spinner_dropdown_item, resolutions)
        resolutionSpinner.adapter = adapter
        resolutionSpinner.setSelection(prefs.getInt("resolution_index", 0))

        // Bitrate
        val bitrateSeekBar = findViewById<SeekBar>(R.id.bitrateSeekBar)
        val bitrateLabel = findViewById<TextView>(R.id.bitrateLabel)
        val savedBitrate = prefs.getInt("bitrate_mbps", 10)
        bitrateSeekBar.progress = savedBitrate - 1
        bitrateLabel.text = "$savedBitrate Mbps"

        bitrateSeekBar.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(seekBar: SeekBar?, progress: Int, fromUser: Boolean) {
                val mbps = progress + 1
                bitrateLabel.text = "$mbps Mbps"
            }
            override fun onStartTrackingTouch(seekBar: SeekBar?) {}
            override fun onStopTrackingTouch(seekBar: SeekBar?) {}
        })

        // Trust status
        val trustStatus = findViewById<TextView>(R.id.trustStatus)
        val forgetTrustButton = findViewById<Button>(R.id.forgetTrustButton)
        val trustedPrefs = getSharedPreferences(MirrorQuicServer.PREFS_NAME, Context.MODE_PRIVATE)
        val hasTrust = trustedPrefs.contains("trusted_desktop_pubkey")
        trustStatus.text = if (hasTrust) "Desktop trusted" else "No desktop trusted"
        forgetTrustButton.visibility = if (hasTrust) android.view.View.VISIBLE else android.view.View.GONE

        forgetTrustButton.setOnClickListener {
            MirrorQuicServer.forgetDesktop(this)
            trustStatus.text = "No desktop trusted"
            forgetTrustButton.visibility = android.view.View.GONE
            Toast.makeText(this, "Desktop trust removed", Toast.LENGTH_SHORT).show()
        }

        // Back button
        findViewById<Button>(R.id.backButton).setOnClickListener {
            finish()
        }

        // Save button
        findViewById<Button>(R.id.saveButton).setOnClickListener {
            prefs.edit()
                .putString("nickname", nicknameInput.text.toString().trim())
                .putInt("resolution_index", resolutionSpinner.selectedItemPosition)
                .putInt("bitrate_mbps", bitrateSeekBar.progress + 1)
                .apply()
            Toast.makeText(this, "Settings saved", Toast.LENGTH_SHORT).show()
            finish()
        }
    }
}

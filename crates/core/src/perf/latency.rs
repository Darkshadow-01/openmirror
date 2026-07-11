use std::time::{Duration, Instant};

/// Pipeline latency measurement for performance profiling
#[derive(Clone)]
pub struct LatencyMeasurement {
    pub capture_to_encode: Duration,
    pub encode_to_transport: Duration,
    pub transport: Duration,
    pub decrypt_to_decode: Duration,
    pub decode_to_render: Duration,
    pub total: Duration,
}

/// Measures end-to-end latency through the capture pipeline
pub struct LatencyProfiler {
    capture_time: Option<Instant>,
    encode_time: Option<Instant>,
    transport_time: Option<Instant>,
    decrypt_time: Option<Instant>,
    decode_time: Option<Instant>,
    measurements: Vec<LatencyMeasurement>,
}

impl Default for LatencyProfiler {
    fn default() -> Self {
        Self::new()
    }
}

impl LatencyProfiler {
    pub fn new() -> Self {
        Self {
            capture_time: None,
            encode_time: None,
            transport_time: None,
            decrypt_time: None,
            decode_time: None,
            measurements: Vec::new(),
        }
    }

    /// Mark capture stage timestamp
    pub fn mark_capture(&mut self) {
        self.capture_time = Some(Instant::now());
    }

    /// Mark encode stage timestamp and calculate capture-to-encode latency
    pub fn mark_encode(&mut self) -> Duration {
        let now = Instant::now();
        let latency = self
            .capture_time
            .map(|t| now.duration_since(t))
            .unwrap_or_default();
        self.encode_time = Some(now);
        latency
    }

    /// Mark transport stage timestamp and calculate encode-to-transport latency
    pub fn mark_transport(&mut self) -> Duration {
        let now = Instant::now();
        let latency = self
            .encode_time
            .map(|t| now.duration_since(t))
            .unwrap_or_default();
        self.transport_time = Some(now);
        latency
    }

    /// Mark decrypt stage timestamp and calculate transport latency
    pub fn mark_decrypt(&mut self) -> Duration {
        let now = Instant::now();
        let latency = self
            .transport_time
            .map(|t| now.duration_since(t))
            .unwrap_or_default();
        self.decrypt_time = Some(now);
        latency
    }

    /// Mark decode stage timestamp and calculate decrypt-to-decode latency
    pub fn mark_decode(&mut self) -> Duration {
        let now = Instant::now();
        let latency = self
            .decrypt_time
            .map(|t| now.duration_since(t))
            .unwrap_or_default();
        self.decode_time = Some(now);
        latency
    }

    /// Mark render stage and calculate total latency
    pub fn mark_render(&mut self) -> LatencyMeasurement {
        let now = Instant::now();
        let decode_to_render = self
            .decode_time
            .map(|t| now.duration_since(t))
            .unwrap_or_default();

        let total = self
            .capture_time
            .map(|t| now.duration_since(t))
            .unwrap_or_default();

        let measurement = LatencyMeasurement {
            capture_to_encode: self
                .encode_time
                .zip(self.capture_time)
                .map(|(e, c)| e.duration_since(c))
                .unwrap_or_default(),
            encode_to_transport: self
                .transport_time
                .zip(self.encode_time)
                .map(|(t, e)| t.duration_since(e))
                .unwrap_or_default(),
            transport: self
                .decrypt_time
                .zip(self.transport_time)
                .map(|(d, t)| d.duration_since(t))
                .unwrap_or_default(),
            decrypt_to_decode: self
                .decode_time
                .zip(self.decrypt_time)
                .map(|(dec, d)| dec.duration_since(d))
                .unwrap_or_default(),
            decode_to_render,
            total,
        };

        self.measurements.push(measurement.clone());

        // Reset for next measurement
        self.capture_time = None;
        self.encode_time = None;
        self.transport_time = None;
        self.decrypt_time = None;
        self.decode_time = None;

        measurement
    }

    /// Get average latency across all measurements
    pub fn average_latency(&self) -> Option<Duration> {
        if self.measurements.is_empty() {
            return None;
        }

        let total: Duration = self.measurements.iter().map(|m| m.total).sum();

        Some(total / self.measurements.len() as u32)
    }

    /// Get P50 latency (median)
    pub fn p50_latency(&self) -> Option<Duration> {
        if self.measurements.is_empty() {
            return None;
        }

        let mut sorted: Vec<Duration> = self.measurements.iter().map(|m| m.total).collect();
        sorted.sort();

        let mid = sorted.len() / 2;
        Some(sorted[mid])
    }

    /// Get P95 latency
    pub fn p95_latency(&self) -> Option<Duration> {
        if self.measurements.is_empty() {
            return None;
        }

        let mut sorted: Vec<Duration> = self.measurements.iter().map(|m| m.total).collect();
        sorted.sort();

        let idx = (sorted.len() as f64 * 0.95) as usize;
        Some(sorted[idx.min(sorted.len() - 1)])
    }

    /// Generate profiling report
    pub fn report(&self) -> ProfilingReport {
        let count = self.measurements.len();

        let avg_capture_to_encode = self.average_duration(|m| m.capture_to_encode);
        let avg_encode_to_transport = self.average_duration(|m| m.encode_to_transport);
        let avg_transport = self.average_duration(|m| m.transport);
        let avg_decrypt_to_decode = self.average_duration(|m| m.decrypt_to_decode);
        let avg_decode_to_render = self.average_duration(|m| m.decode_to_render);
        let avg_total = self.average_latency();

        // Identify top 3 latency sources
        let mut sources: Vec<(String, Duration)> = vec![
            ("capture_to_encode".into(), avg_capture_to_encode),
            ("encode_to_transport".into(), avg_encode_to_transport),
            ("transport".into(), avg_transport),
            ("decrypt_to_decode".into(), avg_decrypt_to_decode),
            ("decode_to_render".into(), avg_decode_to_render),
        ];
        sources.sort_by_key(|a| std::cmp::Reverse(a.1));
        let top_3: Vec<_> = sources.into_iter().take(3).collect();

        ProfilingReport {
            measurement_count: count,
            average_total: avg_total,
            p50_total: self.p50_latency(),
            p95_total: self.p95_latency(),
            average_capture_to_encode: avg_capture_to_encode,
            average_encode_to_transport: avg_encode_to_transport,
            average_transport: avg_transport,
            average_decrypt_to_decode: avg_decrypt_to_decode,
            average_decode_to_render: avg_decode_to_render,
            top_3_latency_sources: top_3,
        }
    }

    fn average_duration(&self, f: fn(&LatencyMeasurement) -> Duration) -> Duration {
        if self.measurements.is_empty() {
            return Duration::ZERO;
        }

        let total: Duration = self.measurements.iter().map(f).sum();
        total / self.measurements.len() as u32
    }
}

#[derive(Debug, Clone)]
pub struct ProfilingReport {
    pub measurement_count: usize,
    pub average_total: Option<Duration>,
    pub p50_total: Option<Duration>,
    pub p95_total: Option<Duration>,
    pub average_capture_to_encode: Duration,
    pub average_encode_to_transport: Duration,
    pub average_transport: Duration,
    pub average_decrypt_to_decode: Duration,
    pub average_decode_to_render: Duration,
    pub top_3_latency_sources: Vec<(String, Duration)>,
}

impl ProfilingReport {
    pub fn print(&self) {
        println!("=== Latency Profiling Report ===");
        println!("Measurements: {}", self.measurement_count);

        if let Some(avg) = self.average_total {
            println!("Average total latency: {:.2}ms", avg.as_secs_f64() * 1000.0);
        }
        if let Some(p50) = self.p50_total {
            println!("P50 total latency: {:.2}ms", p50.as_secs_f64() * 1000.0);
        }
        if let Some(p95) = self.p95_total {
            println!("P95 total latency: {:.2}ms", p95.as_secs_f64() * 1000.0);
        }

        println!("\n--- Stage Breakdown ---");
        println!(
            "Capture → Encode: {:.2}ms",
            self.average_capture_to_encode.as_secs_f64() * 1000.0
        );
        println!(
            "Encode → Transport: {:.2}ms",
            self.average_encode_to_transport.as_secs_f64() * 1000.0
        );
        println!(
            "Transport: {:.2}ms",
            self.average_transport.as_secs_f64() * 1000.0
        );
        println!(
            "Decrypt → Decode: {:.2}ms",
            self.average_decrypt_to_decode.as_secs_f64() * 1000.0
        );
        println!(
            "Decode → Render: {:.2}ms",
            self.average_decode_to_render.as_secs_f64() * 1000.0
        );

        println!("\n--- Top 3 Latency Sources ---");
        for (i, (name, duration)) in self.top_3_latency_sources.iter().enumerate() {
            println!(
                "{}. {}: {:.2}ms",
                i + 1,
                name,
                duration.as_secs_f64() * 1000.0
            );
        }
    }
}

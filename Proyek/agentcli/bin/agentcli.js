#!/usr/bin/env node
/**
 * Shell tipis entri default agentcli.
 * Semua logika sebenarnya ada di src/main.js — dipisah agar script bin tetap
 * berbentuk satu baris import minimal, sekaligus src/main.js bisa langsung
 * di-import untuk dipakai ulang (mis. skenario testing).
 */
import '../src/main.js';

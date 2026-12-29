(function () {
    const bootEl = document.getElementById("listening-boot-data");
    if (!bootEl) return;

    const boot = JSON.parse(bootEl.textContent || "{}");
    const segments = Array.isArray(boot.segments) ? boot.segments : [];
    const completedSet = new Set(boot.completedIndices || []);

    let currentIdx = 0;
    let currentMode = boot.initialMode === "shadowing" ? "shadowing" : "dictation";
    let difficulty = "hard"; // "easy" | "normal" | "hard"
    let showListText = false;
    let loopEnabled = false;
    const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5];
    let playbackRate = 1;

    // YouTube Player state
    let ytPlayer = null;
    let ytReady = false;
    let pollTimer = null;
    let seekConfirmed = false;
    let seekGraceUntil = 0;

    // Dictation state
    let targetTokens = []; // [{ display, clean, revealedByEye, matched }]
    let dictVoiceRec = null;
    let dictVoiceActive = false;

    // Shadowing Recording state
    let mediaRecorder = null;
    let mediaStream = null;
    let audioChunks = [];
    let isRecording = false;
    let recordTimer = null;
    let recordSecs = 0;
    let lastAudioUrl = null;

    function escapeHtml(str) {
        return (str || "")
            .replace(/&/g, "&amp;")
            .replace(/</g, "&lt;")
            .replace(/>/g, "&gt;")
            .replace(/"/g, "&quot;");
    }

    function normalizeToken(word) {
        return (word || "")
            .toLowerCase()
            .replace(/[^a-z0-9]/g, "");
    }

    function currentSegment() {
        return segments[currentIdx] || null;
    }

    // ==================== YOUTUBE IFRAME PLAYER ====================
    window.onYouTubeIframeAPIReady = function () {
        if (!boot.youtubeId) return;
        ytPlayer = new YT.Player("yt-player", {
            videoId: boot.youtubeId,
            playerVars: {
                rel: 0,
                modestbranding: 1,
                cc_load_policy: 0,
                playsinline: 1
            },
            events: {
                onReady: function () {
                    ytReady = true;
                    ytPlayer.setPlaybackRate(playbackRate);
                },
                onStateChange: function (event) {
                    if (event.data === YT.PlayerState.PLAYING) {
                        startSegmentWatch();
                    } else if (
                        event.data === YT.PlayerState.PAUSED ||
                        event.data === YT.PlayerState.ENDED
                    ) {
                        stopSegmentWatch();
                    }
                }
            }
        });
    };

    if (window.YT && window.YT.Player && !ytPlayer) {
        window.onYouTubeIframeAPIReady();
    }

    function segmentStartWithCushion(seg, prevSeg) {
        const start = Number(seg.start_sec) || 0;
        let cushion = 0.15;
        if (prevSeg) {
            const prevEnd = Number(prevSeg.end_sec) || 0;
            const gap = start - prevEnd;
            if (gap >= 0 && gap < 0.15) {
                cushion = Math.max(0.08, gap * 0.5);
            }
        }
        return Math.max(0, start - cushion);
    }

    function segmentEndWithCushion(seg, nextSeg) {
        const start = Number(seg.start_sec) || 0;
        const end = Number(seg.end_sec) || start + 2.0;
        // YouTube IFrame audio buffer + rounded timestamps can lag by 0.35s–0.65s.
        // Give enough tail cushion so the final 1–2 words finish cleanly without being cut off.
        let targetEnd = end + 0.45;
        if (nextSeg) {
            const nextStart = Number(nextSeg.start_sec) || 0;
            if (nextStart > end) {
                const gap = nextStart - end;
                if (gap >= 0.45) {
                    targetEnd = end + Math.min(0.65, gap - 0.05);
                } else {
                    targetEnd = Math.min(nextStart + 0.25, end + 0.38);
                }
            } else {
                targetEnd = end + 0.35;
            }
        } else {
            targetEnd = end + 0.7;
        }
        return Math.max(start + 0.9, targetEnd);
    }

    function currentBounds() {
        const seg = segments[currentIdx] || null;
        if (!seg) return null;
        const prevSeg = currentIdx > 0 ? segments[currentIdx - 1] : null;
        const nextSeg = currentIdx + 1 < segments.length ? segments[currentIdx + 1] : null;
        return {
            seg: seg,
            targetStart: segmentStartWithCushion(seg, prevSeg),
            targetEnd: segmentEndWithCushion(seg, nextSeg)
        };
    }

    function startSegmentWatch() {
        stopSegmentWatch();
        pollTimer = setInterval(function () {
            if (!ytPlayer || !ytReady) return;
            const bounds = currentBounds();
            if (!bounds) return;

            // Never pause while YouTube is still buffering or seeking!
            const playerState = ytPlayer.getPlayerState ? ytPlayer.getPlayerState() : -1;
            if (playerState !== YT.PlayerState.PLAYING) return;

            const now = ytPlayer.getCurrentTime ? ytPlayer.getCurrentTime() : 0;
            const targetStart = bounds.targetStart;
            const targetEnd = bounds.targetEnd;

            // Wait until the asynchronous seekTo() actually lands inside this segment before arming auto-pause
            if (!seekConfirmed) {
                if (now >= targetStart - 0.5 && now < targetEnd) {
                    seekConfirmed = true;
                } else if (Date.now() > seekGraceUntil) {
                    // If seek never settled (e.g. YouTube snapped to keyframe), re-arm safely
                    seekConfirmed = true;
                } else {
                    return;
                }
            }

            if (now >= targetEnd) {
                if (loopEnabled) {
                    seekConfirmed = false;
                    seekGraceUntil = Date.now() + 1400;
                    ytPlayer.seekTo(targetStart, true);
                } else {
                    ytPlayer.pauseVideo();
                    stopSegmentWatch();
                }
            }
        }, 80);
    }

    function stopSegmentWatch() {
        if (pollTimer) {
            clearInterval(pollTimer);
            pollTimer = null;
        }
    }

    function playCurrentSegment() {
        const bounds = currentBounds();
        if (!bounds) return;
        stopSegmentWatch();
        if (ytPlayer && ytReady) {
            const targetStart = bounds.targetStart;
            seekConfirmed = false;
            seekGraceUntil = Date.now() + 1500;
            ytPlayer.setPlaybackRate(playbackRate);
            ytPlayer.seekTo(targetStart, true);
            ytPlayer.playVideo();
            startSegmentWatch();
        } else if (window.speakWord) {
            window.speakWord(bounds.seg.text);
        }
    }

    function togglePlayPauseVideo() {
        if (!ytPlayer || !ytReady) {
            playCurrentSegment();
            return;
        }
        const st = ytPlayer.getPlayerState ? ytPlayer.getPlayerState() : -1;
        if (st === YT.PlayerState.PLAYING) {
            ytPlayer.pauseVideo();
            stopSegmentWatch();
        } else {
            const bounds = currentBounds();
            if (bounds) {
                const now = ytPlayer.getCurrentTime ? ytPlayer.getCurrentTime() : 0;
                const targetStart = bounds.targetStart;
                const targetEnd = bounds.targetEnd;
                if (now < targetStart - 0.3 || now >= targetEnd - 0.2) {
                    seekConfirmed = false;
                    seekGraceUntil = Date.now() + 1500;
                    ytPlayer.seekTo(targetStart, true);
                } else {
                    seekConfirmed = true;
                }
            }
            ytPlayer.setPlaybackRate(playbackRate);
            ytPlayer.playVideo();
            startSegmentWatch();
        }
    }

    function pauseVideoIfPlaying() {
        if (ytPlayer && ytReady && ytPlayer.getPlayerState && ytPlayer.getPlayerState() === YT.PlayerState.PLAYING) {
            ytPlayer.pauseVideo();
        }
        stopSegmentWatch();
    }

    // ==================== PROGRESS & SIDE LIST ====================
    function markSegmentCompleted(idx) {
        if (completedSet.has(idx)) return;
        completedSet.add(idx);
        updateProgressUI();
        renderSegmentList();
        fetch(`/listening/${boot.lessonId}/segments/${idx}/complete`, {
            method: "POST"
        }).catch(function () {});
    }

    function updateProgressUI() {
        const total = segments.length || 1;
        const pct = Math.round((completedSet.size * 100) / total);
        const bar = document.getElementById("lesson-progress-bar");
        if (bar) bar.style.width = `${pct}%`;

        const leftLabel = document.getElementById("left-progress-label");
        if (leftLabel) {
            leftLabel.textContent = `Câu ${currentIdx + 1}/${segments.length} · Đã xong ${completedSet.size}`;
        }
    }

    function renderSegmentList() {
        const container = document.getElementById("segment-list");
        if (!container) return;

        container.innerHTML = segments
            .map(function (seg, idx) {
                const isActive = idx === currentIdx;
                const isDone = completedSet.has(idx);
                const textPreview =
                    showListText || isDone || currentMode === "shadowing"
                        ? escapeHtml(seg.text)
                        : '<span class="inline-block h-2.5 w-36 rounded bg-[#e6ecea]"></span>';

                return `
                    <div onclick="ListeningApp.selectSegment(${idx}, true)"
                         class="rounded-xl px-3 py-2.5 cursor-pointer transition border ${
                             isActive
                                 ? "bg-[#eaf6f4] border-[#1eb8a6]"
                                 : "bg-white border-transparent hover:bg-[#faf9f6]"
                         }">
                        <div class="flex items-center justify-between gap-2 mb-1">
                            <div class="flex items-center gap-2">
                                <span class="h-4 w-4 rounded-full flex items-center justify-center text-[10px] font-bold ${
                                    isDone
                                        ? "bg-[#1eb8a6] text-white"
                                        : isActive
                                        ? "border-2 border-[#0a3d3b] text-[#0a3d3b]"
                                        : "border border-[#cbd8d5] text-[#7d8c8b]"
                                }">${isDone ? "✓" : ""}</span>
                                <span class="text-xs font-extrabold text-[#0a3d3b]">#${idx + 1}</span>
                                ${
                                    isActive
                                        ? '<span class="rounded-full bg-white px-2 py-0.5 text-[10px] font-bold text-[#0e6b5c]">ĐANG HỌC</span>'
                                        : ""
                                }
                            </div>
                            <span class="text-[11px] font-mono ff-muted">${formatTime(seg.start_sec)}</span>
                        </div>
                        <div class="text-xs ff-body pl-6 leading-relaxed">${textPreview}</div>
                    </div>
                `;
            })
            .join("");
    }

    function formatTime(sec) {
        const s = Math.max(0, Math.floor(sec || 0));
        const m = Math.floor(s / 60);
        const rem = s % 60;
        return `${m}:${rem < 10 ? "0" : ""}${rem}`;
    }

    // ==================== DICTATION ENGINE (VISIBLE TEXTAREA + WORD CHIPS) ====================
    function initDictationForSegment(seg) {
        const rawWords = (seg.text || "").split(/\s+/).filter(Boolean);
        targetTokens = rawWords.map(function (w, idx) {
            return {
                display: w,
                clean: normalizeToken(w),
                // In "easy" mode, reveal every 3rd word as an anchor
                easyAnchor: difficulty === "easy" && rawWords.length > 2 && idx % 3 === 0,
                revealedByEye: false,
                matched: false,
                wrongAtPos: false
            };
        });

        const textarea = document.getElementById("dictation-textarea");
        if (textarea) textarea.value = "";

        const answerBox = document.getElementById("dict-answer-box");
        if (answerBox) answerBox.classList.add("hidden");

        evaluateDictationInput();
    }

    function evaluateDictationInput() {
        const textarea = document.getElementById("dictation-textarea");
        const typedRaw = textarea ? textarea.value : "";
        const hasTrailingSpace = /\s$/.test(typedRaw);
        const typedWords = typedRaw
            .split(/\s+/)
            .map(normalizeToken)
            .filter(Boolean);

        // Strict positional word-by-word matching:
        // typedWords[pos] is ONLY compared against the target word at the exact same position `pos`.
        // Typing a word that appears later in the sentence will NEVER light up that later slot.
        let wordPos = 0;
        for (let i = 0; i < targetTokens.length; i++) {
            const target = targetTokens[i];
            target.matched = false;
            target.wrongAtPos = false;

            if (!target.clean) {
                // Pure punctuation token (e.g. "—") does not consume a typed word index
                target.matched = true;
                continue;
            }

            if (wordPos < typedWords.length) {
                if (typedWords[wordPos] === target.clean) {
                    target.matched = true;
                } else {
                    // Only flag as wrong once the user has moved past this word (typed a space or another word)
                    const isFinalized = wordPos < typedWords.length - 1 || hasTrailingSpace;
                    if (isFinalized) {
                        target.wrongAtPos = true;
                    }
                }
            }
            wordPos += 1;
        }

        renderDictationChips();
    }

    function maskWordForDifficulty(token) {
        const inner = (token.display || "").replace(/^[^a-zA-Z0-9]+|[^a-zA-Z0-9]+$/g, "");
        if (!inner) return token.display || "";

        // Exact 1-to-1 masking for every alphanumeric character while preserving internal apostrophes/hyphens:
        // "a" -> "*", "I" -> "*", "to" -> "**", "I'm" -> "*'*", "don't" -> "***'*"
        if (difficulty === "normal") {
            // Never reveal a 1-letter word or add fake extra asterisks ("a" stays "*", not "a*")
            if (token.clean.length <= 1) {
                return inner.replace(/[a-zA-Z0-9]/g, "*");
            }
            let revealedFirst = false;
            return inner.replace(/[a-zA-Z0-9]/g, function (ch) {
                if (!revealedFirst) {
                    revealedFirst = true;
                    return ch;
                }
                return "*";
            });
        }
        return inner.replace(/[a-zA-Z0-9]/g, "*");
    }

    function renderDictationChips() {
        const seg = currentSegment();
        const container = document.getElementById("dictation-word-chips");
        const badge = document.getElementById("dict-sentence-badge");
        const pill = document.getElementById("dict-match-pill");
        if (!seg || !container) return;

        if (badge) badge.textContent = `Câu ${currentIdx + 1}/${segments.length}`;

        const total = targetTokens.length;
        const matchedCount = targetTokens.filter((t) => t.matched).length;
        const scorePct = total > 0 ? Math.round((matchedCount * 100) / total) : 100;
        if (pill) pill.textContent = `${matchedCount} / ${total} · ${scorePct}%`;

        container.innerHTML = targetTokens
            .map(function (tok, idx) {
                const isMatched = tok.matched;
                const isRevealed = !isMatched && (tok.revealedByEye || tok.easyAnchor);

                let chipClass = "dict-word-chip";
                let chipText = maskWordForDifficulty(tok);
                if (isMatched) {
                    chipClass += " dict-word-matched";
                    chipText = tok.display;
                } else if (isRevealed) {
                    chipClass += " dict-word-revealed";
                    chipText = tok.display;
                } else if (tok.wrongAtPos) {
                    chipClass += " dict-word-wrong";
                }

                const eyeColor = isMatched
                    ? "text-[#1eb8a6]"
                    : isRevealed
                    ? "text-amber-600"
                    : "text-[#0a3d3b] hover:text-[#1eb8a6]";

                return `
                    <div class="inline-flex flex-col items-center gap-1">
                        <button type="button"
                                onclick="ListeningApp.toggleWordEye(${idx})"
                                title="${isRevealed ? "Ẩn từ này" : "Xem gợi ý từ này"}"
                                class="p-0.5 transition cursor-pointer ${eyeColor}">
                            <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                                <path stroke-linecap="round" stroke-linejoin="round" d="M2.036 12.322a1.012 1.012 0 0 1 0-.639C3.423 7.51 7.36 4.5 12 4.5c4.638 0 8.573 3.007 9.963 7.178.07.207.07.431 0 .639C20.577 16.49 16.64 19.5 12 19.5c-4.638 0-8.573-3.007-9.963-7.178Z" />
                                <path stroke-linecap="round" stroke-linejoin="round" d="M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z" />
                            </svg>
                        </button>
                        <button type="button"
                                onclick="ListeningApp.toggleWordEye(${idx})"
                                class="${chipClass} cursor-pointer">
                            ${escapeHtml(chipText)}
                        </button>
                    </div>
                `;
            })
            .join("");

        if (total > 0 && matchedCount === total) {
            markSegmentCompleted(currentIdx);
            showDictationAnswerBanner();
        }
    }

    function showDictationAnswerBanner() {
        const seg = currentSegment();
        const box = document.getElementById("dict-answer-box");
        const textEl = document.getElementById("dict-answer-text");
        const viEl = document.getElementById("dict-answer-vi");
        if (!seg || !box) return;
        if (textEl) textEl.textContent = seg.text;
        if (viEl) viEl.textContent = seg.translation || "";
        box.classList.remove("hidden");
    }

    function stopDictationVoice() {
        if (dictVoiceRec) {
            try {
                dictVoiceRec.abort();
            } catch (_) {}
            dictVoiceRec = null;
        }
        dictVoiceActive = false;
        const btn = document.getElementById("dict-voice-btn");
        if (btn) btn.classList.remove("mic-listening");
    }

    function toggleDictationVoiceInput() {
        if (dictVoiceActive) {
            stopDictationVoice();
            return;
        }
        const SpeechRecognition = window.SpeechRecognition || window.webkitSpeechRecognition;
        if (!SpeechRecognition) return;

        pauseVideoIfPlaying();
        const rec = new SpeechRecognition();
        rec.lang = localStorage.getItem("phien_en_accent") || "en-US";
        rec.interimResults = true;
        rec.continuous = false;

        dictVoiceRec = rec;
        dictVoiceActive = true;
        const btn = document.getElementById("dict-voice-btn");
        if (btn) btn.classList.add("mic-listening");

        rec.onresult = function (evt) {
            let transcript = "";
            for (let i = 0; i < evt.results.length; i++) {
                transcript += evt.results[i][0].transcript + " ";
            }
            const textarea = document.getElementById("dictation-textarea");
            if (textarea) {
                textarea.value = transcript.trim();
                evaluateDictationInput();
            }
        };
        rec.onerror = stopDictationVoice;
        rec.onend = stopDictationVoice;
        try {
            rec.start();
        } catch (_) {
            stopDictationVoice();
        }
    }

    // Wire visible textarea cleanly — NEVER clears user's typed text!
    const dictTextarea = document.getElementById("dictation-textarea");
    if (dictTextarea) {
        dictTextarea.addEventListener("input", function () {
            evaluateDictationInput();
        });
        dictTextarea.addEventListener("keydown", function (e) {
            if (e.key === "Tab") {
                e.preventDefault();
                playCurrentSegment();
            } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                e.preventDefault();
                window.ListeningApp.nextSegment();
            }
        });
    }

    // ==================== SHADOWING + AI ANALYSIS ====================
    function renderShadowingSentence(seg) {
        const badge = document.getElementById("shad-sentence-badge");
        const wordsEl = document.getElementById("shadowing-target-words");
        const transEl = document.getElementById("shadowing-translation");
        const analysisBox = document.getElementById("shadowing-analysis-box");
        const audioWrapper = document.getElementById("user-audio-wrapper");

        if (badge) badge.textContent = `Câu ${currentIdx + 1}/${segments.length}`;
        if (analysisBox) analysisBox.classList.add("hidden");
        if (audioWrapper) audioWrapper.classList.add("hidden");

        if (transEl) {
            transEl.textContent = seg.translation || "Chưa có bản dịch cho câu này.";
            transEl.classList.add("hidden");
        }

        if (wordsEl) {
            const tokens = (seg.text || "").split(/\s+/).filter(Boolean);
            wordsEl.innerHTML = tokens
                .map(function (tok) {
                    const clean = tok.replace(/[^a-zA-Z0-9'-]/g, "");
                    return `<button type="button" data-word="${escapeHtml(clean || tok)}" onclick="speakWord(this.dataset.word)" class="rounded-lg px-1 py-0.5 hover:bg-[#eaf6f4] hover:text-[#0f5c58] transition cursor-pointer">${escapeHtml(tok)}</button>`;
                })
                .join(" ");
        }
    }

    async function startRecording() {
        if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
            showShadowingError("Trình duyệt không hỗ trợ thu âm micro.", false);
            return;
        }

        pauseVideoIfPlaying();
        if ("speechSynthesis" in window) window.speechSynthesis.cancel();

        try {
            mediaStream = await navigator.mediaDevices.getUserMedia({ audio: true });
        } catch (err) {
            showShadowingError(
                "Chưa có quyền truy cập Microphone. Hãy cho phép Micro trên thanh địa chỉ trình duyệt rồi thử lại.",
                false
            );
            return;
        }

        const preferredTypes = [
            "audio/webm;codecs=opus",
            "audio/webm",
            "audio/mp4",
            "audio/ogg;codecs=opus"
        ];
        const mimeType =
            preferredTypes.find((t) => window.MediaRecorder && MediaRecorder.isTypeSupported(t)) || "";

        audioChunks = [];
        mediaRecorder = mimeType
            ? new MediaRecorder(mediaStream, { mimeType })
            : new MediaRecorder(mediaStream);

        mediaRecorder.ondataavailable = function (evt) {
            if (evt.data && evt.data.size > 0) {
                audioChunks.push(evt.data);
            }
        };

        mediaRecorder.onstop = function () {
            const finalMime = mediaRecorder.mimeType || mimeType || "audio/webm";
            const blob = new Blob(audioChunks, { type: finalMime });
            cleanupStream();
            handleRecordedBlob(blob, finalMime);
        };

        isRecording = true;
        recordSecs = 0;
        mediaRecorder.start();
        updateRecordUI(true);

        recordTimer = setInterval(function () {
            recordSecs += 1;
            const sub = document.getElementById("shadowing-record-sub");
            if (sub) {
                sub.textContent = `Đang thu âm: 00:${recordSecs < 10 ? "0" : ""}${recordSecs} / 00:30 · Bấm lại hoặc nhấn Space để phân tích`;
            }
            if (recordSecs >= 30) {
                stopRecording();
            }
        }, 1000);
    }

    function stopRecording() {
        if (recordTimer) {
            clearInterval(recordTimer);
            recordTimer = null;
        }
        isRecording = false;
        updateRecordUI(false);
        if (mediaRecorder && mediaRecorder.state !== "inactive") {
            mediaRecorder.stop();
        } else {
            cleanupStream();
        }
    }

    function cleanupStream() {
        if (mediaStream) {
            mediaStream.getTracks().forEach((t) => t.stop());
            mediaStream = null;
        }
    }

    function updateRecordUI(recording) {
        const btn = document.getElementById("shadowing-record-btn");
        const title = document.getElementById("shadowing-record-title");
        const sub = document.getElementById("shadowing-record-sub");
        if (btn) btn.classList.toggle("mic-listening", recording);
        if (title) {
            title.textContent = recording ? "Đang thu âm... Nhấn để dừng & phân tích" : "Nhấn để thu âm";
        }
        if (sub && !recording) {
            sub.textContent = "Tối đa 30 giây · Phím Space · AI sẽ phân tích chính xác lỗi sai";
        }
    }

    function handleRecordedBlob(blob, mimeType) {
        if (lastAudioUrl) URL.revokeObjectURL(lastAudioUrl);
        lastAudioUrl = URL.createObjectURL(blob);

        const audioEl = document.getElementById("user-recording-audio");
        const wrapper = document.getElementById("user-audio-wrapper");
        if (audioEl) audioEl.src = lastAudioUrl;
        if (wrapper) wrapper.classList.remove("hidden");

        const seg = currentSegment();
        if (!seg) return;

        showShadowingLoading();

        const reader = new FileReader();
        reader.onloadend = async function () {
            const dataUrl = typeof reader.result === "string" ? reader.result : "";
            const base64 = dataUrl.includes(",") ? dataUrl.split(",")[1] : "";
            if (!base64) {
                showShadowingError("Không đọc được file thu âm. Hãy thử thu lại.", false);
                return;
            }

            try {
                const resp = await fetch("/listening/shadowing/analyze", {
                    method: "POST",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify({
                        target_text: seg.text,
                        audio_base64: base64,
                        mime_type: mimeType
                    })
                });
                const data = await resp.json();
                if (!resp.ok) {
                    showShadowingError(data.error || "Không thể phân tích âm thanh.", Boolean(data.needs_api_key));
                    return;
                }
                renderShadowingAnalysis(data);
            } catch (err) {
                showShadowingError("Lỗi kết nối khi gửi bản thu âm cho AI.", false);
            }
        };
        reader.readAsDataURL(blob);
    }

    function showShadowingLoading() {
        const box = document.getElementById("shadowing-analysis-box");
        if (!box) return;
        box.classList.remove("hidden");
        box.innerHTML = `
            <div class="flex items-center gap-3 text-sm font-semibold text-[#0a3d3b]">
                <span class="h-4 w-4 rounded-full border-2 border-[#1eb8a6] border-t-transparent animate-spin inline-block"></span>
                <span>AI đang nghe bản thu của bạn và phân tích lỗi phát âm từng từ...</span>
            </div>
        `;
    }

    function showShadowingError(msg, needsApiKey) {
        const box = document.getElementById("shadowing-analysis-box");
        if (!box) return;
        box.classList.remove("hidden");
        const keyHint = needsApiKey
            ? `<div class="mt-2 text-xs ff-body">Hãy điền <code>GEMINI_API_KEY</code> vào file <code>.env</code> ở thư mục gốc rồi khởi động lại server.</div>`
            : "";
        box.innerHTML = `
            <div class="text-sm font-bold text-rose-700">${escapeHtml(msg)}</div>
            ${keyHint}
        `;
    }

    function renderShadowingAnalysis(data) {
        const box = document.getElementById("shadowing-analysis-box");
        if (!box) return;
        box.classList.remove("hidden");

        const score = Number(data.score || 0);
        if (score >= 80) markSegmentCompleted(currentIdx);

        const scoreClass =
            score >= 85
                ? "bg-emerald-50 text-emerald-800 border-emerald-200"
                : score >= 60
                ? "bg-amber-50 text-amber-800 border-amber-200"
                : "bg-rose-50 text-rose-800 border-rose-200";

        const words = Array.isArray(data.words) ? data.words : [];
        const wordChips = words
            .map(function (w) {
                if (w.status === "correct") {
                    return `<span class="inline-flex items-center rounded-xl border border-emerald-200 bg-emerald-50 px-2.5 py-1 text-sm font-bold text-emerald-800">${escapeHtml(w.expected)}</span>`;
                }
                if (w.status === "omitted") {
                    return `<span class="inline-flex items-center rounded-xl border border-rose-200 bg-rose-50 px-2.5 py-1 text-sm font-bold text-rose-700 line-through" title="Bỏ sót">${escapeHtml(w.expected)}</span>`;
                }
                return `<span class="inline-flex items-center gap-1 rounded-xl border border-amber-300 bg-amber-50 px-2.5 py-1 text-sm font-bold text-amber-900" title="${escapeHtml(w.issue_vi || "")}"><span>${escapeHtml(w.expected)}</span>${
                    w.heard ? `<span class="text-[11px] font-medium text-rose-700">(${escapeHtml(w.heard)})</span>` : ""
                }</span>`;
            })
            .join(" ");

        const mistakes = words.filter((w) => w.status !== "correct");
        const mistakesHtml =
            mistakes.length === 0
                ? `<div class="rounded-xl bg-emerald-50 border border-emerald-200 px-4 py-2.5 text-xs font-bold text-emerald-800">✓ Tuyệt vời! Không phát hiện lỗi phát âm hay bỏ sót từ nào.</div>`
                : `<div class="space-y-2">
                    <div class="text-xs font-extrabold uppercase tracking-wide text-rose-700">Các lỗi phát âm &amp; từ bỏ sót (${mistakes.length})</div>
                    ${mistakes
                        .map(function (m) {
                            const tag =
                                m.status === "omitted"
                                    ? '<span class="rounded-full bg-rose-100 text-rose-700 px-2 py-0.5 text-[10px] font-extrabold">BỎ SÓT</span>'
                                    : '<span class="rounded-full bg-amber-100 text-amber-800 px-2 py-0.5 text-[10px] font-extrabold">SAI PHÁT ÂM</span>';
                            const heardPart =
                                m.status === "omitted"
                                    ? '<span class="ff-muted italic">Chưa đọc</span>'
                                    : `Bạn đọc: <strong class="text-rose-700">"${escapeHtml(m.heard || "?")}"</strong>`;
                            return `
                                <div class="rounded-xl border border-[#e5ebe9] bg-[#faf9f6] px-3.5 py-2.5 text-xs">
                                    <div class="flex flex-wrap items-center justify-between gap-2">
                                        <div class="flex items-center gap-2">
                                            ${tag}
                                            <button type="button" data-word="${escapeHtml(m.expected)}" onclick="speakWord(this.dataset.word)" class="font-extrabold text-sm text-[#0a3d3b] hover:underline cursor-pointer">${escapeHtml(m.expected)} 🔊</button>
                                        </div>
                                        <div>${heardPart}</div>
                                    </div>
                                    ${m.issue_vi ? `<div class="mt-1 ff-body">${escapeHtml(m.issue_vi)}</div>` : ""}
                                </div>
                            `;
                        })
                        .join("")}
                   </div>`;

        const extraHtml =
            Array.isArray(data.extra_words) && data.extra_words.length > 0
                ? `<div class="text-xs ff-muted">Từ thừa nghe được: <strong>${escapeHtml(data.extra_words.join(", "))}</strong></div>`
                : "";

        box.innerHTML = `
            <div class="space-y-4">
                <div class="flex flex-wrap items-center justify-between gap-3">
                    <div class="flex items-center gap-2.5">
                        <span class="rounded-full border px-3.5 py-1 text-sm font-extrabold ${scoreClass}">Điểm: ${score}/100</span>
                    </div>
                    <div class="flex items-center gap-3 text-[11px] font-semibold">
                        <span class="text-emerald-700">● Đúng</span>
                        <span class="text-amber-700">● Sai phát âm</span>
                        <span class="text-rose-700">● Bỏ sót</span>
                    </div>
                </div>

                ${data.summary_vi ? `<p class="text-sm font-medium text-[#0a3d3b]">${escapeHtml(data.summary_vi)}</p>` : ""}

                <div class="rounded-xl bg-[#faf9f6] border px-3.5 py-2.5 text-xs ff-body" style="border-color: var(--ff-border);">
                    <span class="font-bold text-[#0a3d3b]">Thực tế AI nghe được:</span>
                    ${data.heard_full ? `"${escapeHtml(data.heard_full)}"` : '<span class="italic ff-muted">(Không nghe rõ giọng nói)</span>'}
                </div>

                <div class="flex flex-wrap gap-1.5">${wordChips}</div>

                ${mistakesHtml}
                ${extraHtml}
            </div>
        `;
    }

    // ==================== PUBLIC CONTROLLER ====================
    window.ListeningApp = {
        setMode: function (mode) {
            if (isRecording) stopRecording();
            stopDictationVoice();
            currentMode = mode === "shadowing" ? "shadowing" : "dictation";

            const dictPanel = document.getElementById("dictation-panel");
            const shadPanel = document.getElementById("shadowing-panel");
            const dictBtn = document.getElementById("mode-btn-dictation");
            const shadBtn = document.getElementById("mode-btn-shadowing");

            if (dictPanel) dictPanel.classList.toggle("hidden", currentMode !== "dictation");
            if (shadPanel) shadPanel.classList.toggle("hidden", currentMode !== "shadowing");

            if (dictBtn) {
                dictBtn.className =
                    currentMode === "dictation"
                        ? "rounded-full px-4 py-1.5 text-xs font-bold bg-[#0a3d3b] text-white transition cursor-pointer"
                        : "rounded-full px-4 py-1.5 text-xs font-bold ff-body hover:text-[#0a3d3b] transition cursor-pointer";
            }
            if (shadBtn) {
                shadBtn.className =
                    currentMode === "shadowing"
                        ? "rounded-full px-4 py-1.5 text-xs font-bold bg-[#0a3d3b] text-white transition cursor-pointer"
                        : "rounded-full px-4 py-1.5 text-xs font-bold ff-body hover:text-[#0a3d3b] transition cursor-pointer";
            }

            const seg = currentSegment();
            if (seg) {
                if (currentMode === "dictation") {
                    initDictationForSegment(seg);
                    if (dictTextarea) dictTextarea.focus();
                } else {
                    renderShadowingSentence(seg);
                }
            }
            renderSegmentList();
        },

        setDifficulty: function (level) {
            difficulty = ["easy", "normal", "hard"].includes(level) ? level : "hard";
            document.querySelectorAll(".diff-pill").forEach(function (btn) {
                const active = btn.dataset.diff === difficulty;
                btn.className = active
                    ? "diff-pill rounded-lg px-3.5 py-1.5 text-xs font-bold bg-[#0a3d3b] text-white cursor-pointer"
                    : "diff-pill rounded-lg px-3.5 py-1.5 text-xs font-bold ff-body cursor-pointer";
            });
            const seg = currentSegment();
            if (seg) {
                targetTokens.forEach(function (tok, idx) {
                    tok.easyAnchor = difficulty === "easy" && targetTokens.length > 2 && idx % 3 === 0;
                });
                renderDictationChips();
            }
        },

        selectSegment: function (idx, autoPlay) {
            if (idx < 0 || idx >= segments.length) return;
            if (isRecording) stopRecording();
            stopDictationVoice();
            currentIdx = idx;
            const seg = currentSegment();
            updateProgressUI();
            renderSegmentList();
            if (seg) {
                initDictationForSegment(seg);
                renderShadowingSentence(seg);
                if (autoPlay) playCurrentSegment();
            }
            if (currentMode === "dictation" && dictTextarea) {
                dictTextarea.focus();
            }
        },

        prevSegment: function () {
            if (currentIdx > 0) this.selectSegment(currentIdx - 1, true);
        },

        nextSegment: function () {
            if (currentIdx + 1 < segments.length) this.selectSegment(currentIdx + 1, true);
        },

        replaySegment: function () {
            playCurrentSegment();
        },

        togglePlayPause: function () {
            togglePlayPauseVideo();
        },

        setSpeed: function (rate) {
            playbackRate = rate;
            if (ytPlayer && ytReady) {
                ytPlayer.setPlaybackRate(rate);
            }
            const label = document.getElementById("dict-speed-label");
            if (label) label.textContent = `${rate}x`;

            document.querySelectorAll(".speed-pill").forEach(function (btn) {
                const isSelected = Number(btn.dataset.speed) === rate;
                btn.className = isSelected
                    ? "speed-pill rounded-full px-2.5 py-1 text-[11px] font-bold bg-[#0a3d3b] text-white cursor-pointer"
                    : "speed-pill rounded-full px-2.5 py-1 text-[11px] font-bold ff-body cursor-pointer";
            });
        },

        cycleSpeed: function () {
            const idx = SPEEDS.indexOf(playbackRate);
            const next = SPEEDS[(idx + 1) % SPEEDS.length];
            this.setSpeed(next);
        },

        toggleListVisibility: function (checked) {
            showListText = Boolean(checked);
            renderSegmentList();
        },

        toggleLoop: function () {
            loopEnabled = !loopEnabled;
            const btn = document.getElementById("dict-loop-btn");
            if (btn) {
                btn.textContent = loopEnabled ? "Lặp: Bật" : "Lặp: Tắt";
                btn.className = loopEnabled
                    ? "rounded-full px-3 py-1 text-xs font-bold bg-[#0a3d3b] text-white transition cursor-pointer"
                    : "rounded-full px-3 py-1 text-xs font-bold ff-body hover:bg-[#eaf6f4] transition cursor-pointer";
            }
        },

        toggleWordEye: function (wordIdx) {
            const tok = targetTokens[wordIdx];
            if (!tok || tok.matched) return;
            tok.revealedByEye = !tok.revealedByEye;
            renderDictationChips();
            if (dictTextarea) dictTextarea.focus();
        },

        revealAllWords: function () {
            for (const tok of targetTokens) {
                if (!tok.matched) tok.revealedByEye = true;
            }
            renderDictationChips();
            showDictationAnswerBanner();
        },

        resetDictation: function () {
            const seg = currentSegment();
            if (seg) {
                initDictationForSegment(seg);
                if (dictTextarea) dictTextarea.focus();
            }
        },

        toggleDictationVoice: function () {
            toggleDictationVoiceInput();
        },

        toggleShadowingTranslation: function () {
            const el = document.getElementById("shadowing-translation");
            if (el) el.classList.toggle("hidden");
        },

        toggleRecording: function () {
            if (isRecording) {
                stopRecording();
            } else {
                startRecording();
            }
        }
    };

    // Global keyboard shortcuts (never steal typing inside textarea/inputs!)
    document.addEventListener("keydown", function (e) {
        const tag = (e.target && e.target.tagName) || "";

        if (e.key === "Tab" && !e.shiftKey) {
            e.preventDefault();
            playCurrentSegment();
            return;
        }

        if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") {
            return;
        }

        if (currentMode === "shadowing" && e.code === "Space") {
            e.preventDefault();
            window.ListeningApp.toggleRecording();
            return;
        }

        if (e.key === "Enter" && currentMode === "shadowing") {
            e.preventDefault();
            window.ListeningApp.nextSegment();
        }
    });

    // Boot
    updateProgressUI();
    window.ListeningApp.setMode(currentMode);
})();

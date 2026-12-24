(function () {
    const bootEl = document.getElementById("speaking-boot-data");
    if (!bootEl) return;

    const boot = JSON.parse(bootEl.textContent || "{}");
    const sessionId = boot.sessionId;
    const threadEl = document.getElementById("speaking-chat-thread");
    const inputEl = document.getElementById("speaking-text-input");
    const errorEl = document.getElementById("speaking-error-box");

    let isSending = false;
    let isRecording = false;
    let mediaRecorder = null;
    let mediaStream = null;
    let audioChunks = [];
    let recordTimer = null;
    let recordSecs = 0;

    function escapeHtml(str) {
        return (str || "")
            .replace(/&/g, "&amp;")
            .replace(/</g, "&lt;")
            .replace(/>/g, "&gt;")
            .replace(/"/g, "&quot;");
    }

    function autoTtsEnabled() {
        const cb = document.getElementById("speaking-auto-tts");
        return cb ? cb.checked : true;
    }

    function scrollToBottom() {
        if (threadEl) {
            threadEl.scrollTop = threadEl.scrollHeight;
        }
    }

    function showError(msg) {
        if (!errorEl) return;
        if (!msg) {
            errorEl.classList.add("hidden");
            errorEl.textContent = "";
            return;
        }
        errorEl.textContent = msg;
        errorEl.classList.remove("hidden");
    }

    function kindLabel(kind) {
        if (kind === "pronunciation") return { text: "Phát âm", cls: "bg-rose-100 text-rose-700" };
        if (kind === "vocabulary") return { text: "Từ vựng", cls: "bg-violet-100 text-violet-700" };
        return { text: "Ngữ pháp", cls: "bg-amber-100 text-amber-800" };
    }

    function renderUserBubble(msg, audioUrl) {
        const audioHtml = audioUrl
            ? `<div class="mt-2"><audio controls src="${audioUrl}" class="h-8 max-w-[230px]"></audio></div>`
            : "";

        return `
            <div class="flex justify-end">
                <div class="max-w-[85%] sm:max-w-[75%] rounded-3xl rounded-br-md bg-[#0a3d3b] text-white px-5 py-3.5 shadow-xs">
                    <div class="text-sm sm:text-[15px] font-medium leading-relaxed">${escapeHtml(msg.text_en)}</div>
                    ${audioHtml}
                </div>
            </div>
        `;
    }

    function renderTeacherCard(msg, idx) {
        const corrections = Array.isArray(msg.corrections) ? msg.corrections : [];
        const suggestions = Array.isArray(msg.suggestions) ? msg.suggestions : [];
        const hasFeedback =
            corrections.length > 0 ||
            Boolean(msg.teacher_comment_vi) ||
            Boolean(msg.corrected_sentence) ||
            suggestions.length > 0;

        let feedbackHtml = "";
        if (hasFeedback) {
            const correctionsBlock =
                corrections.length > 0
                    ? `<div class="space-y-2">
                        <div class="text-xs font-extrabold uppercase tracking-wide text-rose-700">Chỗ cần sửa (${corrections.length})</div>
                        ${corrections
                            .map(function (c) {
                                const k = kindLabel(c.kind);
                                return `
                                    <div class="rounded-2xl border border-rose-100 bg-rose-50/60 px-3.5 py-2.5 text-xs">
                                        <div class="flex flex-wrap items-center gap-2">
                                            <span class="rounded-full px-2 py-0.5 text-[10px] font-extrabold ${k.cls}">${k.text}</span>
                                            <span class="font-bold text-rose-700 line-through">${escapeHtml(c.wrong)}</span>
                                            <span class="ff-muted">&rarr;</span>
                                            <button type="button" data-word="${escapeHtml(c.fix)}" onclick="speakWord(this.dataset.word)" class="font-extrabold text-[#0a3d3b] hover:underline cursor-pointer">${escapeHtml(c.fix)} 🔊</button>
                                        </div>
                                        ${c.explanation_vi ? `<p class="mt-1 ff-body leading-relaxed">${escapeHtml(c.explanation_vi)}</p>` : ""}
                                    </div>
                                `;
                            })
                            .join("")}
                       </div>`
                    : msg.is_natural
                    ? `<div class="inline-flex items-center gap-1.5 rounded-full bg-emerald-50 border border-emerald-200 px-3 py-1 text-xs font-bold text-emerald-800">✓ Câu này bạn nói rất chuẩn và tự nhiên!</div>`
                    : "";

            const correctedSentenceBlock =
                msg.corrected_sentence && corrections.length > 0
                    ? `<div class="rounded-2xl bg-[#f4faf9] border border-[#cdeae5] px-3.5 py-2.5 flex items-center justify-between gap-2">
                        <div class="text-xs">
                            <span class="font-bold text-[#0a3d3b]">Câu đúng:</span>
                            <span class="font-semibold text-[#0a3d3b] ml-1">"${escapeHtml(msg.corrected_sentence)}"</span>
                        </div>
                        <button type="button" data-word="${escapeHtml(msg.corrected_sentence)}" onclick="speakWord(this.dataset.word)" class="ff-pill-secondary h-7 w-7 p-0 shrink-0" title="Nghe câu chuẩn">
                            <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                                <path stroke-linecap="round" stroke-linejoin="round" d="M19.114 5.636a9 9 0 0 1 0 12.728M16.463 8.288a5.25 5.25 0 0 1 0 7.424M6.75 8.25l4.72-4.72a.75.75 0 0 1 1.28.53v15.88a.75.75 0 0 1-1.28.53l-4.72-4.72H4.51c-.88 0-1.704-.507-1.938-1.354A9.009 9.009 0 0 1 2.25 12c0-.83.112-1.633.322-2.396C2.806 8.756 3.63 8.25 4.51 8.25H6.75Z" />
                            </svg>
                        </button>
                       </div>`
                    : "";

            const commentBlock = msg.teacher_comment_vi
                ? `<p class="text-xs sm:text-sm ff-body leading-relaxed">${escapeHtml(msg.teacher_comment_vi)}</p>`
                : "";

            const suggestionsBlock =
                suggestions.length > 0
                    ? `<div class="rounded-2xl bg-[#fffbeb] border border-[#fde68a] p-3.5 space-y-2">
                        <div class="text-xs font-extrabold text-[#92400e]">Gợi ý mở rộng &amp; nói hay hơn</div>
                        ${suggestions
                            .map(function (s) {
                                return `
                                    <div class="flex items-start justify-between gap-2 text-xs">
                                        <div>
                                            <div class="font-bold text-[#0a3d3b]">"${escapeHtml(s.sentence_en)}"</div>
                                            ${s.note_vi ? `<div class="mt-0.5 text-[#78350f]">${escapeHtml(s.note_vi)}</div>` : ""}
                                        </div>
                                        <button type="button" data-word="${escapeHtml(s.sentence_en)}" onclick="speakWord(this.dataset.word)" class="shrink-0 rounded-full bg-white border border-[#fcd34d] h-7 w-7 flex items-center justify-center text-[#92400e] hover:bg-[#fef3c7] cursor-pointer" title="Nghe câu gợi ý">
                                            <svg class="w-3.5 h-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                                                <path stroke-linecap="round" stroke-linejoin="round" d="M19.114 5.636a9 9 0 0 1 0 12.728M16.463 8.288a5.25 5.25 0 0 1 0 7.424M6.75 8.25l4.72-4.72a.75.75 0 0 1 1.28.53v15.88a.75.75 0 0 1-1.28.53l-4.72-4.72H4.51c-.88 0-1.704-.507-1.938-1.354A9.009 9.009 0 0 1 2.25 12c0-.83.112-1.633.322-2.396C2.806 8.756 3.63 8.25 4.51 8.25H6.75Z" />
                                            </svg>
                                        </button>
                                    </div>
                                `;
                            })
                            .join("")}
                       </div>`
                    : "";

            feedbackHtml = `
                <div class="space-y-3 pb-4 mb-4 border-b" style="border-color: var(--ff-border);">
                    ${commentBlock}
                    ${correctionsBlock}
                    ${correctedSentenceBlock}
                    ${suggestionsBlock}
                </div>
            `;
        }

        const transId = `teacher-vi-${idx}-${Date.now()}`;
        const replyBlock = msg.text_en
            ? `<div>
                <div class="flex items-start justify-between gap-3">
                    <p class="text-[15px] sm:text-base font-bold text-[#0a3d3b] leading-relaxed">${escapeHtml(msg.text_en)}</p>
                    <button type="button"
                            data-word="${escapeHtml(msg.text_en)}"
                            onclick="speakWord(this.dataset.word)"
                            class="ff-pill-secondary shrink-0 h-8 w-8 p-0"
                            title="Nghe giáo viên nói">
                        <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                            <path stroke-linecap="round" stroke-linejoin="round" d="M19.114 5.636a9 9 0 0 1 0 12.728M16.463 8.288a5.25 5.25 0 0 1 0 7.424M6.75 8.25l4.72-4.72a.75.75 0 0 1 1.28.53v15.88a.75.75 0 0 1-1.28.53l-4.72-4.72H4.51c-.88 0-1.704-.507-1.938-1.354A9.009 9.009 0 0 1 2.25 12c0-.83.112-1.633.322-2.396C2.806 8.756 3.63 8.25 4.51 8.25H6.75Z" />
                        </svg>
                    </button>
                </div>
                ${
                    msg.text_vi
                        ? `<div class="mt-2">
                               <button type="button" onclick="document.getElementById('${transId}').classList.toggle('hidden')" class="text-[11px] font-bold text-[#158f80] hover:underline cursor-pointer">
                                   Xem dịch tiếng Việt
                               </button>
                               <p id="${transId}" class="hidden mt-1 text-xs ff-body">${escapeHtml(msg.text_vi)}</p>
                           </div>`
                        : ""
                }
               </div>`
            : "";

        return `
            <div class="flex justify-start">
                <div class="max-w-[92%] sm:max-w-[84%] rounded-3xl rounded-bl-md bg-white border p-5 shadow-2xs" style="border-color: var(--ff-border);">
                    <div class="flex items-center gap-2 mb-2.5">
                        <span class="h-6 w-6 rounded-full bg-[#eaf6f4] text-[#0a3d3b] text-xs font-extrabold flex items-center justify-center">G</span>
                        <span class="text-xs font-extrabold ff-heading">Giáo viên Speaking</span>
                    </div>
                    ${feedbackHtml}
                    ${replyBlock}
                </div>
            </div>
        `;
    }

    function appendPendingIndicator(label) {
        const el = document.createElement("div");
        el.id = "speaking-pending-row";
        el.className = "flex justify-start";
        el.innerHTML = `
            <div class="rounded-3xl rounded-bl-md bg-white border px-5 py-3.5 text-xs font-semibold text-[#0a3d3b] flex items-center gap-2.5" style="border-color: var(--ff-border);">
                <span class="h-3.5 w-3.5 rounded-full border-2 border-[#1eb8a6] border-t-transparent animate-spin inline-block"></span>
                <span>${escapeHtml(label)}</span>
            </div>
        `;
        threadEl.appendChild(el);
        scrollToBottom();
    }

    function removePendingIndicator() {
        const el = document.getElementById("speaking-pending-row");
        if (el) el.remove();
    }

    function setBusy(busy) {
        isSending = busy;
        const sendBtn = document.getElementById("speaking-send-btn");
        const micBtn = document.getElementById("speaking-mic-btn");
        if (sendBtn) sendBtn.disabled = busy;
        if (micBtn) micBtn.disabled = busy;
        if (inputEl) inputEl.disabled = busy;
    }

    async function submitTurnPayload(payload, localAudioUrl) {
        showError("");
        setBusy(true);
        appendPendingIndicator(
            payload.audio_base64
                ? "Giáo viên đang nghe câu trả lời và phân tích lỗi cho bạn..."
                : "Giáo viên đang kiểm tra câu trả lời của bạn..."
        );

        try {
            const resp = await fetch(`/speaking/${sessionId}/turn`, {
                method: "POST",
                headers: { "Content-Type": "application/json" },
                body: JSON.stringify(payload)
            });
            const data = await resp.json();
            removePendingIndicator();

            if (!resp.ok) {
                showError(data.error || "Không thể gửi câu trả lời.");
                return;
            }

            if (data.user_message) {
                threadEl.insertAdjacentHTML(
                    "beforeend",
                    renderUserBubble(data.user_message, localAudioUrl)
                );
            }
            if (data.teacher_message) {
                threadEl.insertAdjacentHTML(
                    "beforeend",
                    renderTeacherCard(data.teacher_message, threadEl.children.length)
                );
                if (autoTtsEnabled() && data.teacher_message.text_en && window.speakWord) {
                    window.speakWord(data.teacher_message.text_en);
                }
            }
            scrollToBottom();
        } catch (err) {
            removePendingIndicator();
            showError("Lỗi kết nối tới server.");
        } finally {
            setBusy(false);
            if (inputEl) inputEl.focus();
        }
    }

    async function startRecording() {
        if (isSending) return;
        showError("");
        if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
            showError("Trình duyệt không hỗ trợ thu âm micro.");
            return;
        }
        if (window.stopAllSpeech) window.stopAllSpeech();

        try {
            mediaStream = await navigator.mediaDevices.getUserMedia({ audio: true });
        } catch (_) {
            showError("Chưa có quyền dùng Microphone. Hãy cho phép Micro trên trình duyệt.");
            return;
        }

        const preferred = [
            "audio/webm;codecs=opus",
            "audio/webm",
            "audio/mp4",
            "audio/ogg;codecs=opus"
        ];
        const mimeType =
            preferred.find((t) => window.MediaRecorder && MediaRecorder.isTypeSupported(t)) || "";

        audioChunks = [];
        mediaRecorder = mimeType
            ? new MediaRecorder(mediaStream, { mimeType })
            : new MediaRecorder(mediaStream);

        mediaRecorder.ondataavailable = function (evt) {
            if (evt.data && evt.data.size > 0) audioChunks.push(evt.data);
        };

        mediaRecorder.onstop = function () {
            const finalMime = mediaRecorder.mimeType || mimeType || "audio/webm";
            const blob = new Blob(audioChunks, { type: finalMime });
            cleanupStream();
            const audioUrl = URL.createObjectURL(blob);

            const reader = new FileReader();
            reader.onloadend = function () {
                const dataUrl = typeof reader.result === "string" ? reader.result : "";
                const base64 = dataUrl.includes(",") ? dataUrl.split(",")[1] : "";
                if (!base64) {
                    showError("Không đọc được bản thu âm.");
                    return;
                }
                submitTurnPayload(
                    { text: "", audio_base64: base64, mime_type: finalMime },
                    audioUrl
                );
            };
            reader.readAsDataURL(blob);
        };

        isRecording = true;
        recordSecs = 0;
        mediaRecorder.start();
        updateMicUI(true);

        recordTimer = setInterval(function () {
            recordSecs += 1;
            const status = document.getElementById("speaking-mic-status");
            if (status) {
                status.textContent = `🎙 Đang thu âm: 00:${recordSecs < 10 ? "0" : ""}${recordSecs} / 00:45 — Bấm micro hoặc nhấn Space để gửi`;
            }
            if (recordSecs >= 45) stopRecording();
        }, 1000);
    }

    function stopRecording() {
        if (recordTimer) {
            clearInterval(recordTimer);
            recordTimer = null;
        }
        isRecording = false;
        updateMicUI(false);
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

    function updateMicUI(recording) {
        const btn = document.getElementById("speaking-mic-btn");
        const status = document.getElementById("speaking-mic-status");
        if (btn) btn.classList.toggle("mic-listening", recording);
        if (status) {
            if (recording) {
                status.classList.remove("hidden");
                status.textContent = "🎙 Đang thu âm: 00:00 / 00:45 — Bấm micro hoặc nhấn Space để gửi";
            } else {
                status.classList.add("hidden");
                status.textContent = "";
            }
        }
    }

    window.SpeakingApp = {
        toggleRecord: function () {
            if (isRecording) {
                stopRecording();
            } else {
                startRecording();
            }
        },
        sendText: function () {
            if (isSending || isRecording) return;
            const text = inputEl ? inputEl.value.trim() : "";
            if (!text) {
                if (inputEl) inputEl.focus();
                return;
            }
            inputEl.value = "";
            submitTurnPayload({ text, audio_base64: "", mime_type: "" }, null);
        }
    };

    document.addEventListener("keydown", function (e) {
        const tag = (e.target && e.target.tagName) || "";
        if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
        if (e.code === "Space") {
            e.preventDefault();
            window.SpeakingApp.toggleRecord();
        }
    });

    // Hydrate existing conversation history
    const initialMessages = Array.isArray(boot.messages) ? boot.messages : [];
    initialMessages.forEach(function (msg, idx) {
        if (msg.role === "user") {
            threadEl.insertAdjacentHTML("beforeend", renderUserBubble(msg, null));
        } else {
            threadEl.insertAdjacentHTML("beforeend", renderTeacherCard(msg, idx));
        }
    });
    scrollToBottom();

    // Auto-read opening question on brand new conversation
    if (
        initialMessages.length === 1 &&
        initialMessages[0].role === "teacher" &&
        autoTtsEnabled() &&
        window.speakWord
    ) {
        setTimeout(function () {
            window.speakWord(initialMessages[0].text_en);
        }, 350);
    }
})();

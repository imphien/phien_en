(function () {
    const bootEl = document.getElementById("writing-boot-data");
    if (!bootEl) return;

    const boot = JSON.parse(bootEl.textContent || "{}");
    let items = Array.isArray(boot.items) ? boot.items : [];
    let currentStyle = boot.style === "dialogue" ? "dialogue" : "paragraph";
    const lessonId = boot.lessonId;

    let currentIdx = 0;
    let hintsShown = 0;
    let showMasked = false;
    let showSample = false;
    let isChecking = false;
    let isRefreshing = false;
    let showingSummary = false;

    const textarea = document.getElementById("writing-answer-input");

    function escapeHtml(str) {
        return (str || "")
            .replace(/&/g, "&amp;")
            .replace(/</g, "&lt;")
            .replace(/>/g, "&gt;")
            .replace(/"/g, "&quot;");
    }

    function currentItem() {
        return items[currentIdx] || null;
    }

    function maskSentence(text) {
        return (text || "")
            .split(/(\s+)/)
            .map(function (part) {
                if (/^\s+$/.test(part)) return part;
                return part.replace(/[a-zA-Z0-9]/g, "*");
            })
            .join("");
    }

    function kindBadge(kind) {
        if (kind === "vocabulary") return { text: "Từ vựng", cls: "bg-violet-100 text-violet-700" };
        if (kind === "spelling") return { text: "Chính tả", cls: "bg-rose-100 text-rose-700" };
        if (kind === "naturalness") return { text: "Tự nhiên", cls: "bg-sky-100 text-sky-700" };
        return { text: "Ngữ pháp", cls: "bg-amber-100 text-amber-800" };
    }

    function showRefreshStatus(type, html) {
        const el = document.getElementById("writing-refresh-status");
        if (!el) return;
        if (!html) {
            el.classList.add("hidden");
            el.innerHTML = "";
            return;
        }
        el.className = "rounded-2xl border px-4 py-3 text-xs font-semibold ";
        if (type === "error") {
            el.className += "border-rose-200 bg-rose-50 text-rose-800";
        } else if (type === "success") {
            el.className += "border-[#bde4de] bg-[#eaf6f4] text-[#0a3d3b]";
        } else {
            el.className += "border-[#e5ebe9] bg-white text-[#0a3d3b]";
        }
        el.innerHTML = html;
    }

    function renderProgressSegments() {
        const bar = document.getElementById("writing-progress-segments");
        if (!bar) return;
        bar.style.gridTemplateColumns = `repeat(${Math.max(items.length, 1)}, minmax(0, 1fr))`;

        bar.innerHTML = items
            .map(function (it, idx) {
                const isActive = idx === currentIdx && !showingSummary;
                const done = Boolean(it.last_evaluation);
                let bg = "bg-[#e3ece9] hover:bg-[#cde0db]";
                if (isActive) {
                    bg = "bg-[#0a3d3b]";
                } else if (done) {
                    const s = it.last_evaluation.score || 0;
                    bg = s >= 80 ? "bg-[#1eb8a6]" : "bg-[#f59e0b]";
                }
                return `<button type="button" onclick="WritingApp.selectItem(${idx})" title="Câu ${idx + 1}" class="h-2 rounded-full transition cursor-pointer ${bg}"></button>`;
            })
            .join("");
    }

    function renderHints() {
        const item = currentItem();
        const label = document.getElementById("writing-hint-label");
        const box = document.getElementById("writing-hints-box");
        const totalHints = item && Array.isArray(item.hints) ? item.hints.length : 0;

        if (label) label.textContent = `GỢI Ý ${Math.min(hintsShown, totalHints)}/${totalHints}`;
        if (!box) return;

        if (hintsShown === 0 || totalHints === 0) {
            box.classList.add("hidden");
            box.innerHTML = "";
            return;
        }

        const visible = item.hints.slice(0, hintsShown);
        box.classList.remove("hidden");
        box.innerHTML = visible
            .map(function (h, i) {
                return `<div><strong class="text-[#92400e]">Gợi ý ${i + 1}:</strong> ${escapeHtml(h)}</div>`;
            })
            .join("");
    }

    function renderMaskedAndSample() {
        const item = currentItem();
        const maskBox = document.getElementById("writing-masked-sample-box");
        const sampleBox = document.getElementById("writing-sample-box");
        const sampleText = document.getElementById("writing-sample-text");
        if (!item) return;

        if (maskBox) {
            maskBox.textContent = maskSentence(item.sample_en);
            maskBox.classList.toggle("hidden", !showMasked);
        }
        if (sampleText) sampleText.textContent = item.sample_en;
        if (sampleBox) sampleBox.classList.toggle("hidden", !showSample);
    }

    function renderEvaluation(evalData) {
        const box = document.getElementById("writing-result-box");
        if (!box) return;

        if (!evalData) {
            box.classList.add("hidden");
            box.innerHTML = "";
            return;
        }

        const score = Number(evalData.score || 0);
        const scoreStyle =
            score >= 85
                ? "bg-emerald-50 text-emerald-800 border-emerald-200"
                : score >= 65
                ? "bg-amber-50 text-amber-800 border-amber-200"
                : "bg-rose-50 text-rose-800 border-rose-200";
        const verdict =
            score >= 90
                ? "Xuất sắc!"
                : score >= 80
                ? "Khá tốt!"
                : score >= 60
                ? "Đúng ý, cần chỉnh vài lỗi"
                : "Cần sửa lại câu này";

        const corrections = Array.isArray(evalData.corrections) ? evalData.corrections : [];
        const alternatives = Array.isArray(evalData.alternatives) ? evalData.alternatives : [];

        const correctionsHtml =
            corrections.length > 0
                ? `<div class="space-y-2">
                    <div class="text-xs font-extrabold uppercase tracking-wide text-rose-700">Điểm cần sửa (${corrections.length})</div>
                    ${corrections
                        .map(function (c) {
                            const b = kindBadge(c.kind);
                            return `
                                <div class="rounded-2xl border border-rose-100 bg-rose-50/60 px-4 py-2.5 text-xs">
                                    <div class="flex flex-wrap items-center gap-2">
                                        <span class="rounded-full px-2 py-0.5 text-[10px] font-extrabold ${b.cls}">${b.text}</span>
                                        <span class="font-bold text-rose-700 line-through">${escapeHtml(c.wrong)}</span>
                                        <span class="ff-muted">&rarr;</span>
                                        <span class="font-extrabold text-[#0a3d3b]">${escapeHtml(c.fix)}</span>
                                    </div>
                                    ${c.explanation_vi ? `<p class="mt-1 ff-body leading-relaxed">${escapeHtml(c.explanation_vi)}</p>` : ""}
                                </div>
                            `;
                        })
                        .join("")}
                   </div>`
                : `<div class="rounded-2xl bg-emerald-50 border border-emerald-200 px-4 py-2.5 text-xs font-bold text-emerald-800">✓ Không phát hiện lỗi ngữ pháp hay từ vựng nào!</div>`;

        const correctedHtml = evalData.corrected_sentence
            ? `<div class="rounded-2xl bg-[#f4faf9] border border-[#cdeae5] px-4 py-3 flex items-center justify-between gap-3">
                <div class="text-xs sm:text-sm">
                    <div class="text-[11px] font-bold text-[#0e6b5c] uppercase tracking-wide">Bản sửa chuẩn</div>
                    <div class="mt-0.5 font-extrabold text-[#0a3d3b]">${escapeHtml(evalData.corrected_sentence)}</div>
                </div>
                <button type="button" data-word="${escapeHtml(evalData.corrected_sentence)}" onclick="speakWord(this.dataset.word)" class="ff-pill-secondary h-8 w-8 p-0 shrink-0" title="Nghe câu chuẩn">
                    <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                        <path stroke-linecap="round" stroke-linejoin="round" d="M19.114 5.636a9 9 0 0 1 0 12.728M16.463 8.288a5.25 5.25 0 0 1 0 7.424M6.75 8.25l4.72-4.72a.75.75 0 0 1 1.28.53v15.88a.75.75 0 0 1-1.28.53l-4.72-4.72H4.51c-.88 0-1.704-.507-1.938-1.354A9.009 9.009 0 0 1 2.25 12c0-.83.112-1.633.322-2.396C2.806 8.756 3.63 8.25 4.51 8.25H6.75Z" />
                    </svg>
                </button>
               </div>`
            : "";

        const alternativesHtml =
            alternatives.length > 0
                ? `<div class="rounded-2xl bg-[#fffbeb] border border-[#fde68a] p-4 space-y-2.5">
                    <div class="text-xs font-extrabold text-[#92400e]">Cách diễn đạt tự nhiên / hay hơn</div>
                    ${alternatives
                        .map(function (alt) {
                            return `
                                <div class="flex items-start justify-between gap-2 text-xs">
                                    <div>
                                        <div class="font-bold text-[#0a3d3b]">"${escapeHtml(alt.sentence_en)}"</div>
                                        ${alt.note_vi ? `<div class="mt-0.5 text-[#78350f]">${escapeHtml(alt.note_vi)}</div>` : ""}
                                    </div>
                                    <button type="button" data-word="${escapeHtml(alt.sentence_en)}" onclick="speakWord(this.dataset.word)" class="shrink-0 rounded-full bg-white border border-[#fcd34d] h-7 w-7 flex items-center justify-center text-[#92400e] hover:bg-[#fef3c7] cursor-pointer" title="Nghe câu gợi ý">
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

        box.classList.remove("hidden");
        box.innerHTML = `
            <div class="space-y-4">
                <div class="flex flex-wrap items-center justify-between gap-2">
                    <div class="flex items-center gap-2.5">
                        <span class="rounded-full border px-3.5 py-1 text-sm font-extrabold ${scoreStyle}">Điểm: ${score}/100</span>
                        <span class="text-sm font-extrabold ff-heading">${verdict}</span>
                    </div>
                </div>

                ${evalData.summary_vi ? `<p class="text-sm ff-body leading-relaxed">${escapeHtml(evalData.summary_vi)}</p>` : ""}

                ${correctionsHtml}
                ${correctedHtml}
                ${alternativesHtml}
            </div>
        `;
    }

    function renderCurrentItem() {
        const item = currentItem();
        if (!item) return;

        showingSummary = false;
        document.getElementById("writing-practice-stage").classList.remove("hidden");
        document.getElementById("writing-summary-view").classList.add("hidden");

        hintsShown = 0;
        showMasked = false;
        showSample = false;

        document.getElementById("writing-index-label").textContent = `${currentIdx + 1}/${items.length}`;
        document.getElementById("writing-vi-prompt").textContent = item.vi;

        // Previous-sentence continuity context
        const ctxBox = document.getElementById("writing-context-box");
        if (ctxBox) {
            if (currentIdx > 0 && items[currentIdx - 1]) {
                const prev = items[currentIdx - 1];
                const sp = prev.speaker ? `<strong class="text-[#0a3d3b]">${escapeHtml(prev.speaker)}:</strong> ` : "";
                ctxBox.innerHTML = `<span class="font-bold">Câu trước:</span> ${sp}${escapeHtml(prev.vi)}`;
                ctxBox.classList.remove("hidden");
            } else {
                ctxBox.classList.add("hidden");
                ctxBox.innerHTML = "";
            }
        }

        // Speaker badge for dialogue mode
        const speakerRow = document.getElementById("writing-speaker-row");
        const speakerBadge = document.getElementById("writing-speaker-badge");
        if (speakerRow && speakerBadge) {
            if (item.speaker) {
                speakerBadge.textContent = `${item.speaker} nói:`;
                speakerRow.classList.remove("hidden");
            } else {
                speakerRow.classList.add("hidden");
            }
        }

        if (textarea) {
            textarea.value = item.user_answer || "";
            textarea.focus();
        }

        const prevBtn = document.getElementById("writing-prev-btn");
        const nextBtn = document.getElementById("writing-next-btn");
        if (prevBtn) prevBtn.disabled = currentIdx === 0;
        if (nextBtn) {
            nextBtn.innerHTML =
                currentIdx + 1 >= items.length ? "Xem tổng kết &rarr;" : "Câu tiếp theo &rarr;";
        }

        renderProgressSegments();
        renderHints();
        renderMaskedAndSample();
        renderEvaluation(item.last_evaluation || null);
    }

    function renderSummaryView() {
        showingSummary = true;
        document.getElementById("writing-practice-stage").classList.add("hidden");
        const sumEl = document.getElementById("writing-summary-view");
        sumEl.classList.remove("hidden");
        renderProgressSegments();

        const graded = items.filter((it) => Boolean(it.last_evaluation));
        const avg =
            graded.length > 0
                ? Math.round(graded.reduce((acc, it) => acc + (it.last_evaluation.score || 0), 0) / graded.length)
                : 0;

        // Build complete assembled model passage / dialogue
        const fullSampleText = items.map((it) => it.sample_en).join(" ");
        const fullPassageHtml =
            currentStyle === "dialogue"
                ? `<div class="space-y-1.5 text-sm text-[#0a3d3b]">${items
                      .map(
                          (it) =>
                              `<div><strong class="text-[#0e6b5c]">${escapeHtml(it.speaker || "Người nói")}:</strong> ${escapeHtml(it.sample_en)}</div>`
                      )
                      .join("")}</div>`
                : `<p class="text-sm leading-relaxed text-[#0a3d3b]">${escapeHtml(fullSampleText)}</p>`;

        const rows = items
            .map(function (it, idx) {
                const ev = it.last_evaluation;
                const badge = ev
                    ? `<span class="rounded-full px-2.5 py-0.5 text-xs font-extrabold ${
                          ev.score >= 80
                              ? "bg-emerald-50 text-emerald-800"
                              : ev.score >= 60
                              ? "bg-amber-50 text-amber-800"
                              : "bg-rose-50 text-rose-700"
                      }">${ev.score}/100</span>`
                    : `<span class="rounded-full bg-[#f1f4f3] px-2.5 py-0.5 text-xs font-semibold ff-muted">Chưa làm</span>`;
                const sp = it.speaker ? `<span class="text-[#0e6b5c]">[${escapeHtml(it.speaker)}]</span> ` : "";

                return `
                    <div onclick="WritingApp.selectItem(${idx})" class="rounded-2xl border p-4 hover:border-[#1eb8a6] transition cursor-pointer bg-white" style="border-color: var(--ff-border);">
                        <div class="flex items-start justify-between gap-3">
                            <div>
                                <div class="text-xs font-bold ff-muted">Câu ${idx + 1}</div>
                                <div class="text-sm font-extrabold ff-heading mt-0.5">${sp}${escapeHtml(it.vi)}</div>
                                ${it.user_answer ? `<div class="mt-1 text-xs ff-body">Bạn viết: <strong>${escapeHtml(it.user_answer)}</strong></div>` : ""}
                                <div class="mt-1 text-xs text-[#0e6b5c]">Câu mẫu: ${escapeHtml(it.sample_en)}</div>
                            </div>
                            ${badge}
                        </div>
                    </div>
                `;
            })
            .join("");

        sumEl.innerHTML = `
            <div class="text-center pb-5 border-b" style="border-color: var(--ff-border);">
                <h2 class="text-2xl font-extrabold ff-heading">Tổng kết: ${escapeHtml(boot.topic)}</h2>
                <p class="mt-1.5 text-sm ff-body">Đã chấm <strong>${graded.length}/${items.length}</strong> câu · Điểm trung bình: <strong class="text-[#0a3d3b]">${avg}/100</strong></p>
                <div class="mt-4 flex flex-wrap justify-center gap-2.5">
                    <button type="button" onclick="WritingApp.selectItem(${currentIdx})" class="ff-pill-secondary px-5 py-2 text-xs">Quay lại làm tiếp</button>
                    <button type="button" onclick="WritingApp.refreshQuestions()" class="ff-pill-primary px-5 py-2 text-xs">↻ Tạo bộ câu hỏi mới</button>
                    <a href="/writing" class="ff-pill-muted px-5 py-2 text-xs">Chọn chủ đề khác</a>
                </div>
            </div>

            <!-- Full Assembled Passage / Dialogue -->
            <div class="rounded-2xl ff-mint-panel p-5">
                <div class="flex items-center justify-between gap-2 mb-2.5">
                    <span class="text-xs font-extrabold uppercase tracking-wide text-[#0a3d3b]">
                        ${currentStyle === "dialogue" ? "Toàn bộ đoạn hội thoại hoàn chỉnh (EN)" : "Toàn bộ đoạn văn hoàn chỉnh (EN)"}
                    </span>
                    <button type="button"
                            data-word="${escapeHtml(fullSampleText)}"
                            onclick="speakWord(this.dataset.word)"
                            class="ff-pill-secondary px-3 py-1 text-xs">
                        Nghe cả đoạn 🔊
                    </button>
                </div>
                ${fullPassageHtml}
            </div>

            <div class="space-y-3">${rows}</div>
        `;
    }

    async function checkCurrentAnswer() {
        if (isChecking || isRefreshing) return;
        const item = currentItem();
        if (!item || !textarea) return;

        const answer = textarea.value.trim();
        if (!answer) {
            textarea.focus();
            textarea.classList.add("border-rose-400");
            setTimeout(() => textarea.classList.remove("border-rose-400"), 600);
            return;
        }

        isChecking = true;
        const btn = document.getElementById("writing-check-btn");
        if (btn) btn.disabled = true;

        const resultBox = document.getElementById("writing-result-box");
        if (resultBox) {
            resultBox.classList.remove("hidden");
            resultBox.innerHTML = `
                <div class="flex items-center gap-3 text-sm font-semibold text-[#0a3d3b]">
                    <span class="h-4 w-4 rounded-full border-2 border-[#1eb8a6] border-t-transparent animate-spin inline-block"></span>
                    <span>AI đang chấm điểm và phân tích bản dịch của bạn...</span>
                </div>
            `;
        }

        try {
            const resp = await fetch(`/writing/${lessonId}/check`, {
                method: "POST",
                headers: { "Content-Type": "application/json" },
                body: JSON.stringify({
                    item_index: currentIdx,
                    user_answer: answer
                })
            });
            const data = await resp.json();
            if (!resp.ok) {
                if (resultBox) {
                    resultBox.innerHTML = `<div class="text-sm font-bold text-rose-700">${escapeHtml(data.error || "Không thể chấm điểm câu này.")}</div>`;
                }
                return;
            }

            item.user_answer = answer;
            item.last_evaluation = data;
            renderProgressSegments();
            renderEvaluation(data);
        } catch (_) {
            if (resultBox) {
                resultBox.innerHTML = `<div class="text-sm font-bold text-rose-700">Lỗi kết nối tới server.</div>`;
            }
        } finally {
            isChecking = false;
            if (btn) btn.disabled = false;
        }
    }

    async function refreshQuestions() {
        if (isRefreshing || isChecking) return;
        const styleSelect = document.getElementById("writing-refresh-style");
        const chosenStyle = styleSelect ? styleSelect.value : currentStyle;

        isRefreshing = true;
        const btn = document.getElementById("writing-refresh-btn");
        const label = document.getElementById("writing-refresh-label");
        if (btn) btn.disabled = true;
        if (label) label.textContent = "Đang tạo...";

        showRefreshStatus(
            "info",
            `<span class="inline-flex items-center gap-2"><span class="h-3.5 w-3.5 rounded-full border-2 border-[#1eb8a6] border-t-transparent animate-spin inline-block"></span> AI đang tạo bộ câu hỏi ${chosenStyle === "dialogue" ? "hội thoại" : "đoạn văn"} mới có đầu có cuối...</span>`
        );

        try {
            const resp = await fetch(`/writing/${lessonId}/refresh`, {
                method: "POST",
                headers: { "Content-Type": "application/json" },
                body: JSON.stringify({ style: chosenStyle })
            });
            const data = await resp.json();
            if (!resp.ok) {
                showRefreshStatus("error", escapeHtml(data.error || "Không thể tạo bộ câu hỏi mới."));
                return;
            }

            if (Array.isArray(data.items) && data.items.length > 0) {
                items = data.items;
                currentStyle = data.style === "dialogue" ? "dialogue" : "paragraph";
                currentIdx = 0;

                const sub = document.getElementById("writing-style-subtitle");
                if (sub) sub.textContent = currentStyle === "dialogue" ? "Dịch Hội thoại" : "Dịch Đoạn văn";

                renderCurrentItem();
                showRefreshStatus(
                    "success",
                    `✓ Đã tạo bộ câu hỏi ${currentStyle === "dialogue" ? "hội thoại" : "đoạn văn"} mới (${items.length} câu)!`
                );
                setTimeout(() => showRefreshStatus("", ""), 3500);
            }
        } catch (_) {
            showRefreshStatus("error", "Lỗi kết nối khi tạo bộ câu hỏi mới.");
        } finally {
            isRefreshing = false;
            if (btn) btn.disabled = false;
            if (label) label.textContent = "Câu hỏi mới";
        }
    }

    if (textarea) {
        textarea.addEventListener("keydown", function (e) {
            if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                checkCurrentAnswer();
            }
        });
    }

    window.WritingApp = {
        selectItem: function (idx) {
            if (idx < 0 || idx >= items.length) return;
            currentIdx = idx;
            renderCurrentItem();
        },
        prevItem: function () {
            if (currentIdx > 0) {
                currentIdx -= 1;
                renderCurrentItem();
            }
        },
        nextItem: function () {
            if (currentIdx + 1 < items.length) {
                currentIdx += 1;
                renderCurrentItem();
            } else {
                renderSummaryView();
            }
        },
        toggleSummaryView: function () {
            if (showingSummary) {
                renderCurrentItem();
            } else {
                renderSummaryView();
            }
        },
        toggleMaskedSample: function () {
            showMasked = !showMasked;
            renderMaskedAndSample();
        },
        toggleSampleAnswer: function () {
            showSample = !showSample;
            renderMaskedAndSample();
        },
        revealNextHint: function () {
            const item = currentItem();
            const total = item && Array.isArray(item.hints) ? item.hints.length : 0;
            if (hintsShown < total) {
                hintsShown += 1;
                renderHints();
            }
        },
        resetCurrent: function () {
            const item = currentItem();
            if (item) {
                item.user_answer = "";
                item.last_evaluation = null;
            }
            hintsShown = 0;
            showMasked = false;
            showSample = false;
            if (textarea) {
                textarea.value = "";
                textarea.focus();
            }
            renderProgressSegments();
            renderHints();
            renderMaskedAndSample();
            renderEvaluation(null);
        },
        speakSample: function () {
            const item = currentItem();
            if (item && window.speakWord) window.speakWord(item.sample_en);
        },
        checkAnswer: checkCurrentAnswer,
        refreshQuestions: refreshQuestions
    };

    const firstUngraded = items.findIndex((it) => !it.last_evaluation);
    currentIdx = firstUngraded >= 0 ? firstUngraded : 0;
    renderCurrentItem();
})();

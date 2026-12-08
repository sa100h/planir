-- jobs.response_code: HTTP-код ответа, который вызвал отказ задачи (P10-T5).
--
-- Код ответа STT-провайдера, на который упала задача `voice.process`: 4xx
-- (битый файл, неверный MIME) или 5xx (сбой whisper). `NULL` — код не имеет
-- отношения к задаче (нет обработчика, сбой БД, истечение аренды): такие
-- отказы записываются без кода, как и раньше.
--
-- CHECK ограничен диапазоном валидных кодов ответа; NULL разрешён, поэтому
-- «нет кода» и «код вне диапазона» не ломают существующие строки.
ALTER TABLE jobs
  ADD COLUMN response_code INT CHECK (response_code IS NULL OR (response_code >= 100 AND response_code <= 599));

CREATE INDEX jobs_response_code ON jobs (response_code);

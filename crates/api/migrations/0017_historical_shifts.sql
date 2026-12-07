-- Смены, созданные автоматически из «Таблицы продаж» для прошлых дней, когда смену не открывали.
-- Такая смена сразу закрыта: она нужна для привязки продаж, отчётов и истории, но кассу по ней не сдавали.
ALTER TABLE shifts ADD COLUMN historical boolean NOT NULL DEFAULT false;

-- Продавцы могут вносить продажи за прошлые дни из таблицы без ручного открытия смены.
-- Для уже существующих ролей «Продавец» добавляем право один раз.
UPDATE roles
SET permissions = array_append(permissions, 'sale.without_shift')
WHERE key = 'cashier'
  AND NOT ('sale.without_shift' = ANY(permissions));

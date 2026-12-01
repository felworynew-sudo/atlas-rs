import { useMemo, useState } from 'react';
import { api } from '../api';
import { useSession } from '../session';
import { Header, useToast } from '../ui';

type CopyResult = {
  sourceName: string;
  targetName: string;
  targetStoreId: string;
  products: number;
  priceTypePrices: number;
};

/**
 * Копирование каталога филиала: доступность товаров, цена продажи и ручные цены
 * ценовых категорий. Можно выбрать существующий филиал или создать новый —
 * он сразу получит каталог источника.
 */
export default function CatalogCopy() {
  const s = useSession();
  const [toast, say] = useToast();
  const stores = s.stores;
  const [source, setSource] = useState(stores[0]?.id ?? '');
  const [mode, setMode] = useState<'existing' | 'new'>('existing');
  const [target, setTarget] = useState(stores.find((x) => x.id !== stores[0]?.id)?.id ?? '');
  const [name, setName] = useState('');
  const [address, setAddress] = useState('');
  const [copyPrices, setCopyPrices] = useState(true);
  const [copyActive, setCopyActive] = useState(true);
  const [copyPriceTypes, setCopyPriceTypes] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<CopyResult | null>(null);

  const targets = useMemo(() => stores.filter((x) => x.id !== source), [stores, source]);
  const same = mode === 'existing' && (!target || target === source);
  const invalid = !source || same || (mode === 'new' && !name.trim());

  async function run() {
    if (invalid) return;
    if (!confirm('Скопировать каталог? Цены и доступность товаров у получателя будут перезаписаны.')) return;
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      const res = await api<CopyResult>(`/stores/${source}/copy-catalog`, {
        method: 'POST',
        body: {
          ...(mode === 'existing' ? { targetStoreId: target } : { name: name.trim(), address: address.trim() }),
          copyPrices,
          copyActive,
          copyPriceTypes,
        },
      });
      setResult(res);
      await s.reload();
      say(`Каталог скопирован: ${res.products} товаров`);
      if (mode === 'new') {
        setMode('existing');
        setTarget(res.targetStoreId);
        setName('');
        setAddress('');
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Ошибка');
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <Header title="Копирование каталога" />
      <main className="page">
        <p className="sub" style={{ marginBottom: 18, maxWidth: 620 }}>
          Переносит в другой филиал весь каталог источника: доступность товаров, цену продажи
          и ручные цены ценовых категорий. Товары и их состав не дублируются — они общие для организации.
        </p>

        <label className="field">
          <span>Филиал-источник</span>
          <select value={source} onChange={(e) => { setSource(e.target.value); setResult(null); }}>
            {stores.map((st) => <option key={st.id} value={st.id}>{st.name}</option>)}
          </select>
        </label>

        <div className="field">
          <span>Куда скопировать</span>
          <div className="row" style={{ gap: 8 }}>
            <label className="row" style={{ gap: 6 }}>
              <input type="radio" checked={mode === 'existing'} onChange={() => setMode('existing')} />
              <span>В существующий</span>
            </label>
            <label className="row" style={{ gap: 6 }}>
              <input type="radio" checked={mode === 'new'} onChange={() => setMode('new')} />
              <span>В новый филиал</span>
            </label>
          </div>
        </div>

        {mode === 'existing' ? (
          <label className="field">
            <span>Филиал-получатель</span>
            <select value={target} onChange={(e) => { setTarget(e.target.value); setResult(null); }}>
              <option value="">Выберите филиал</option>
              {targets.map((st) => <option key={st.id} value={st.id}>{st.name}</option>)}
            </select>
          </label>
        ) : (
          <>
            <label className="field">
              <span>Название нового филиала</span>
              <input type="text" value={name} placeholder="Москва, ТРЦ «Саларис»" onChange={(e) => setName(e.target.value)} />
            </label>
            <label className="field">
              <span>Адрес</span>
              <input type="text" value={address} placeholder="Киевское шоссе, 23-й км, д. 1" onChange={(e) => setAddress(e.target.value)} />
            </label>
          </>
        )}

        <label className="row" style={{ marginBottom: 10 }}>
          <input type="checkbox" checked={copyPrices} onChange={(e) => setCopyPrices(e.target.checked)} style={{ width: 22, height: 22 }} />
          <span>Копировать цены продажи</span>
        </label>
        <label className="row" style={{ marginBottom: 10 }}>
          <input type="checkbox" checked={copyActive} onChange={(e) => setCopyActive(e.target.checked)} style={{ width: 22, height: 22 }} />
          <span>Копировать доступность товаров (какие показывать в филиале)</span>
        </label>
        <label className="row" style={{ marginBottom: 18 }}>
          <input type="checkbox" checked={copyPriceTypes} onChange={(e) => setCopyPriceTypes(e.target.checked)} style={{ width: 22, height: 22 }} />
          <span>Копировать ручные цены ценовых категорий</span>
        </label>

        {error && <div className="error" role="alert">{error}</div>}
        {result && (
          <div className="card" style={{ borderColor: 'var(--ok, #2e7d32)' }}>
            <div className="title">Готово</div>
            <div className="sub">
              «{result.sourceName}» → «{result.targetName}»: товаров {result.products}
              {result.priceTypePrices ? `, цен категорий ${result.priceTypePrices}` : ''}
            </div>
          </div>
        )}

        <button className="btn" disabled={busy || invalid} onClick={run}>
          {busy ? 'Копирую…' : 'Скопировать каталог'}
        </button>
      </main>
      {toast}
    </>
  );
}

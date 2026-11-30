import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { Select } from './Select';

const OPTS = [
  { value: 'merge', label: 'Merge commit' },
  { value: 'squash', label: 'Squash' },
  { value: 'ff', label: 'Fast-forward' },
];

function Harness({ onChange }: { onChange: (v: string) => void }) {
  const [v, setV] = useState('merge');
  return (
    <>
      <Select
        label="Merge method"
        value={v}
        options={OPTS}
        onChange={(x) => {
          setV(x);
          onChange(x);
        }}
      />
      <button>elsewhere</button>
    </>
  );
}

describe('Select', () => {
  it('shows the current option and is a collapsed combobox', () => {
    render(<Harness onChange={() => {}} />);
    const box = screen.getByRole('combobox', { name: 'Merge method' });
    expect(box.textContent).toContain('Merge commit');
    expect(box.getAttribute('aria-expanded')).toBe('false');
    expect(box.getAttribute('aria-haspopup')).toBe('listbox');
    expect(screen.queryByRole('listbox')).toBeNull();
  });

  it('opens with ArrowDown, moves and picks with Enter', async () => {
    const onChange = vi.fn();
    render(<Harness onChange={onChange} />);
    const box = screen.getByRole('combobox', { name: 'Merge method' });
    box.focus();
    await userEvent.keyboard('{ArrowDown}');
    const list = screen.getByRole('listbox');
    expect(box.getAttribute('aria-expanded')).toBe('true');
    expect(screen.getByRole('option', { name: 'Merge commit' }).getAttribute('aria-selected')).toBe('true');
    expect(list).toBeTruthy();
    await userEvent.keyboard('{ArrowDown}{Enter}');
    expect(onChange).toHaveBeenCalledWith('squash');
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(box.textContent).toContain('Squash');
    expect(document.activeElement).toBe(box);
  });

  it('Escape closes without changing', async () => {
    const onChange = vi.fn();
    render(<Harness onChange={onChange} />);
    const box = screen.getByRole('combobox', { name: 'Merge method' });
    box.focus();
    await userEvent.keyboard('{ArrowDown}{ArrowDown}{Escape}');
    expect(onChange).not.toHaveBeenCalled();
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(box.textContent).toContain('Merge commit');
  });

  it('picks by click and closes on an outside click', async () => {
    const onChange = vi.fn();
    render(<Harness onChange={onChange} />);
    const box = screen.getByRole('combobox', { name: 'Merge method' });
    await userEvent.click(box);
    await userEvent.click(screen.getByRole('option', { name: 'Fast-forward' }));
    expect(onChange).toHaveBeenCalledWith('ff');
    await userEvent.click(box);
    expect(screen.getByRole('listbox')).toBeTruthy();
    fireEvent.mouseDown(screen.getByText('elsewhere'));
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it('jumps by typed letter and supports Home/End', async () => {
    const onChange = vi.fn();
    render(<Harness onChange={onChange} />);
    const box = screen.getByRole('combobox', { name: 'Merge method' });
    box.focus();
    await userEvent.keyboard('{Enter}f{Enter}');
    expect(onChange).toHaveBeenLastCalledWith('ff');
    await userEvent.keyboard('{Enter}{Home}{Enter}');
    expect(onChange).toHaveBeenLastCalledWith('merge');
  });
});

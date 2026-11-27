import { useId, type InputHTMLAttributes } from 'react';
import { Textured } from './Textured';

interface Props extends InputHTMLAttributes<HTMLInputElement> {
  label: string;
}

/** Labelled text input on a parchment strip; dark ink text for contrast. */
export function TextInput({ label, id, className, ...rest }: Props) {
  const auto = useId();
  const inputId = id ?? auto;
  return (
    <label className={`field ${className ?? ''}`} htmlFor={inputId}>
      <span className="field-label">{label}</span>
      <Textured kind="parchment" seedKey={`input:${label}`} className="field-strip">
        <input id={inputId} {...rest} />
      </Textured>
    </label>
  );
}

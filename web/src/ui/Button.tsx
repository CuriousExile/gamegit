import { useRef, type ButtonHTMLAttributes } from 'react';
import { useTexture } from './useTexture';

type Variant = 'brass' | 'wood' | 'wax' | 'shield';

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  seedKey?: string;
}

const KIND = { brass: 'brass', wood: 'woodbtn', wax: 'wax', shield: 'shieldi' } as const;

/**
 * Native <button> with a material: brass plaque (primary), wooden board (secondary),
 * wax seal (dangerous, icon-only), iron shield (icon-only).
 */
export function Button({ variant = 'wood', seedKey, className, children, type = 'button', ...rest }: Props) {
  const ref = useRef<HTMLButtonElement>(null);
  const key = seedKey ?? `btn:${variant}:${typeof children === 'string' ? children : ''}`;
  useTexture(ref, KIND[variant], key);
  return (
    <button ref={ref} type={type} className={`tex btn btn-${variant} ${className ?? ''}`} {...rest}>
      {children}
    </button>
  );
}

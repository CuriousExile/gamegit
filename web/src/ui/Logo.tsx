import { Link } from 'react-router';
import { Sprite } from './Sprite';

/** The Gamegit mark on the top beam: home link; the sword swings on hover and focus. */
export function Logo() {
  return (
    <Link to="/" className="logo" aria-label="Gamegit home">
      <span className="logo-sword" aria-hidden>
        <Sprite name="sword" scale={3} />
      </span>
      <span className="logo-word" aria-hidden>
        Gamegit
      </span>
    </Link>
  );
}
